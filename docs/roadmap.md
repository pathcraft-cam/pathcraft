# PathCraft roadmap

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

Milestone detail. The one-page summary is [ROADMAP.md](../ROADMAP.md); `cargo xtask roadmap`
prints each milestone's progress.

Exit criteria are measurable: corpus metrics, tests and gates, not impressions. "Gates green" means
the full "before you finish" checklist in [AGENTS.md](../AGENTS.md) passes in CI on every Tier 1
platform ([architecture §2](architecture.md#platforms-and-toolchain)), plus the wasm check. An
exit criterion counts only once that full run on `main` is green, and is ticked with the tests or
gate that prove it.

CI (GitHub Actions) has three parts (owner, 2026-12-06, D80). A pull request that is ready for
review runs the **quick check**, `cargo xtask ci --quick` (every gate but the full `cargo test`, of
which it runs the job crate's integration tests that read the corpus jobs, and the STEP corpus; the
golden gate runs every corpus job with 8 threads only and not at all when nothing the pull request
changes shapes output, D111; `.github/workflows/ci.yml`). The **full gate**, the full `cargo xtask
ci` with the STEP corpus (read with a read-only deploy key; the run fails when that gate cannot run)
and cargo deny, runs once per merge group in GitHub's **merge queue**
([workflow.md](workflow.md#merge-queue); D129), on the merge group's commit, as parallel jobs (D96)
and only for what the group can affect (D111). The ruleset on `main` requires a pull request and the
merge queue, whose required checks are `gate` and `owner-paths`; the owner adding a pull request to
the queue is the approval (D83, D129), and GitHub lands a green merge group by moving `main` to the
tested commit. The push run that landing starts skips the full gate, since `main`'s tree is then
exactly the tree the full gate passed; a push the merge queue did not land runs it again as the
fail-safe. Before marking a pull request ready, its author runs `cargo xtask ci --quick` and the
tests of the crates it changes. Why: the full suite takes about 45 minutes on a 4-vCPU runner, the
same as locally; running it once per merge group instead of per pull request and again on `main`
keeps runs from repeating. Every pull request in the queue gets a merge group of its own (its merge
onto `main` and the pull requests ahead of it) and its own run, and with ALLGREEN the queue lands
only green ones, so each state of `main` the queue makes was tested for what its change can affect.
A red `main` is fixed before any other work. `owner-paths` refuses a pull request that mixes the
oracle's paths with other files (D35). Pull requests run Linux x86_64, Windows x86_64 and wasm, and
`main` plus a nightly run cover the full Tier 1 and Tier 2 matrix. Every job runs on GitHub's
standard hosted runners, which the public repository uses without a minute limit (4 vCPU on Linux);
the merge queue's jobs run side by side on the merge group's commit (D96).

Cargo deny is part of the full gate (D80): it runs in the merge queue when a merge group selects
everything, on pushes to `main` the merge queue did not gate, and in the nightly full run, which runs
when `main` moved since the last green one (D111).

Estimates are **agent-hours** (one coding agent with tool access, tests and review fixes
included). So far they run 5–8× high: read them as relative sizes until they are recalibrated at
the end of M1 against the elapsed times each package's pull request states (D39). The limit on
progress is the owner's time (oracle packages, reviews, decisions, hardware checks);
[ROADMAP.md](../ROADMAP.md) lists what waits on the owner.

Work packages have IDs `Mn.k`. IDs are stable: a dropped package keeps its number unused, new
packages get the next free k, and a milestone inserted between two others takes the earlier
one's number and a letter (M2b). A milestone gets its package table when the one before it is
under way. A package is done when its pull request is merged; the pull request of a milestone's
first package sets its state in ROADMAP.md to `under way` (`cargo xtask docs` counts a pull
request's own package as done), and the pull request that finishes a milestone's last package
fills the **Done** column with `✓ #n (N h)` (D38) and updates ROADMAP.md. When every open
package of a milestone waits on the owner, agents may start the next one (D41). **Blocked by**
lists the open owner questions (`Dn`) that must be answered before the milestone starts; an
agent never starts a milestone whose line is not empty.

Coverage means the share of target cells within tolerance of the target surface (part +
allowance, or the achievable surface), as the oracle computes it ([oracle.md](oracle.md)).

---

## Stages

The stage moves only when every item of its gate passes. Moving the stage is an owner decision;
[ROADMAP.md](../ROADMAP.md) shows the current one.

| Stage | Gate | Expected at |
|---|---|---|
| plan | Design and roadmap under owner review; no code | before M0 |
| pre-alpha | Every M0 exit criterion passes in CI | end of M0 (reached 2026-10-27, D37) |
| alpha | Every M1 exit criterion passes, and the owner has cut at least 3 corpus 2.5D parts from verified PathCraft output on one committed controller (the owner's Makera Z1 Pro, the `makera` dialect, D100) without a surprise (sign-off noted in the commit that moves the stage) | end of M1 |
| beta | Every M2–M4 exit criterion passes; every v1 operation is reachable from the UI, the CLI and MCP | end of M4 |
| 1.0 | Every M5 exit criterion passes, including the owner's hardware sign-off per dialect family | end of M5 |

---

v1.0 (M0–M5) machines in 3 axes. From M0 on, every format and interface has its multi-axis
shape ([architecture §12](architecture.md#12-multi-axis-design)). The 4th axis follows in M6 and
M7, then 5-axis.

## M0 — Walking skeleton + oracle (≈ 78 h)

Blocked by: —

Goal: the whole chain end to end on the simplest case: workspace, gates and CI; STL import, flat
end mill, facing, GRBL post, G-code reader, heightmap oracle and verifier; the CLI and an MCP
server over one command registry; 5 corpus parts with goldens; multi-axis-ready formats.

| ID | Work package | h | Done |
|---|---|---|---|
| M0.1 | Repository skeleton, lints, `deny.toml`, xtask, CI, `ATTRIBUTION.md` | 8 | ✓ #5 |
| M0.2 | geom, mesh and tool minimal: STL import, flat cutter | 6 | ✓ #5 |
| M0.3 | job, IR and machine formats and schemas, with the multi-axis fields | 8 | ✓ #5 |
| M0.4 | Facing strategy and simple linking | 6 | ✓ #5 |
| M0.5 | GRBL post and preamble | 4 | ✓ #5 |
| M0.6 | G-code lexer, parser, modal interpreter | 8 | ✓ #5 |
| M0.7 | Oracle for flat cutters | 16 | ✓ #5 |
| M0.8 | Engine: registry, commands, Host, diagnostics | 6 | ✓ #5 |
| M0.9 | `pathcraft-cli` and PNG render, panic guard | 4 | ✓ #5 |
| M0.10 | Stdio MCP server | 4 | ✓ #5 |
| M0.11 | Corpus (5 parts), goldens, injected-fault tests | 4 | ✓ #5 |
| M0.12 | kin: chain types, `fk`, `ik` without rotary motion | 4 | ✓ #5 |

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

## M1 — 2.5D core (≈ 176 h)

Blocked by: —

Goal: 2.5D machining from drawings: profile (inside/outside, climb/conventional, tabs), offset
pocketing with islands and zigzag clearing, drilling, ramp/helix/plunge entries and lead arcs,
ordering, DXF and SVG import, arcs in the output, the LinuxCNC, Smoothieware and Makera posts,
unreachable-material warnings, a corpus of 15 parts or more. The oracle (the owner, D28, or an
oracle-only agent session the owner assigns, D33; it lands before the generators it judges)
gains arcs and helices, `KeepOut` fixtures, the achievable surface and coverage against it, and
G61 where documented (D29). A 2D job is verified against the setup's `verify_part` when given,
else against a part derived from the drawing and the operations (D30), built by
`pathcraft-reference` (D36).

| ID | Work package | h | Done |
|---|---|---|---|
| M1.1 | geom 2D: polylines with arcs, regions with holes | 10 | ✓ #6 |
| M1.2 | geom offsets of regions with holes | 12 | ✓ #6 |
| M1.3 | DXF import | 12 | ✓ #6 |
| M1.4 | SVG import | 10 | ✓ #6 |
| M1.5 | job: `profile`, `pocket` and `drill`, 2D parts, geometry selection | 6 | ✓ #6 |
| M1.6 | engine, CLI and MCP: 2D parts, `verify_part` (D30) | 4 | ✓ #14 |
| M1.7 | Drilling strategy | 8 | ✓ #6 |
| M1.8 | Ordering (nearest neighbour, 2-opt) | 6 | ✓ #6 |
| M1.9 | Profile strategy | 14 | ✓ #6 |
| M1.10 | Pocket strategy | 16 | ✓ #6 |
| M1.11 | Entries and leads | 10 | ✓ #6, #14 |
| M1.12 | Unreachable-region warnings | 6 | ✓ #6 |
| M1.13 | Arc output (GRBL, LinuxCNC), LinuxCNC post | 8 | ✓ #27 (0.8 h) |
| M1.14 | Corpus to 15 parts, goldens, injected faults | 8 | ✓ #14 |
| M1.16 | Derived verification part (D30) | 12 | ✓ #14 |
| M1.17 | `pathcraft-reference` crate (D36) | 8 | ✓ #20 (0.4 h) |
| M1.18 | Smoothieware post: the stock `smoothieware` dialect from documentation, arcs off, not accepted on hardware (D100); no end word (D101), no G40 or G80 in the preamble (D102); goldens for the five corpus parts that cover the dialect, the others `golden: false` and checked by `verify-corpus` (D128) | 2 | |
| M1.19 | Oracle: the reader profiles of `smoothieware` and `makera` (owner paths, D33: the oracle-only session the owner assigns; lands before M1.18 and M1.20) | 4 | |
| M1.20 | Makera dialect on the shared Smoothieware table, machine definitions `makera-z1` and `makera-z1-pro`, goldens; after the owner's kit results (architecture §6) | 4 | |
| M1.15 | M1 oracle (owner, D28, D33): arcs and helices, `KeepOut`, achievable surface, G61 | 16 | ✓ #20 (0.7 h) |

Exit criteria:
- [ ] Corpus (15 parts) × applicable ops: 0 gouge, rapid, limit or envelope errors.
- [ ] Pocket and profile coverage ≥ 99.5 % against the achievable surface. Every remaining region > 0.1 mm² is reported as an `unreachable` warning with location.
  Holding tabs are intended leftover: each tab is a declared ignore region, not a miss (owner
  decision; the oracle accepts such regions). The reference rebuilds the tab regions from the
  job (D47, architecture §3); a drilled hole larger than its tool is a warning, and the corpus
  drills each hole with a tool that matches it (D48).
- [ ] Analytic pocket volumes (rectangle, circle, 2 islands) within the bound; hole-centre error ≤ 0.25 cell on the 5-diameter hole grid.
- [ ] "Slot narrower than tool" yields an `unreachable` warning and no toolpath into it.
- [ ] Ordering: total rapid length on the hole-grid part ≤ 1.10 × the best known tour (computed offline by brute force or Concorde, stored in expect.json).
- [ ] Output passes the GRBL arc-radius check after rounding (0 arc errors in a parser run in grbl mode).
- [ ] The Makera dialect verified on the owner's Makera Z1 Pro before its post lands (I/J mode, unlisted preamble words, firmware build and `grbl_mode`, arc-radius check; architecture §6), results recorded in gcode.md. The stock `smoothieware` dialect is written from documentation and marked as not accepted on hardware (D100).

## M2 — Desktop UI v1 (≈ 120 h)

Blocked by: —

Goal: the egui/wgpu desktop app (`apps/pathcraft` over `crates/ui-egui`): job editing, part,
stock and toolpath view, simulation playback from the oracle's stock model, the verify report with
click-to-locate, export locked until verified. Every action goes through a registry command. A
local control channel and an offscreen snapshot example let agents drive and look at the app
([control-protocol.md](control-protocol.md)).

| ID | Work package | h | Done |
|---|---|---|---|
| M2.1 | App shell, desktop `Host`, panic guard, headless test harness | 14 | ✓ #26 (1.0 h) |
| M2.2 | Job editing commands, undo and redo | 14 | ✓ #25 (0.6 h) |
| M2.3 | The D42 layout, editors, manual Calculate | 22 | ✓ #39 (0.8 h) |
| M2.4 | 3D view of part, stock and toolpath | 20 | ✓ #41 (1.0 h) |
| M2.5 | Bottom panel, status bar, export locked until verified | 14 | ✓ #46 (0.8 h) |
| M2.6 | Simulation playback from the oracle's stock model | 14 | ✓ #48 (1.2 h) |
| M2.7 | Control channel and snapshot example | 14 | ✓ #40 (0.7 h) |
| M2.8 | Scripted UI test of the M1 pocket job; every action a registry id | 8 | ✓ #52 (0.9 h) |

Exit criteria (met 2026-12-18: the full CI run on `main`, 50030501442, is green on every platform):
- [x] A scripted UI test (egui_kittest or headless harness) builds the M1 pocket job from scratch. Its G-code is byte-identical to the CLI result. *(tests: `the_scripted_ui_builds_the_pocket_job_byte_identical_to_the_cli` (apps/pathcraft-cli/tests/ui_script.rs))*
- [x] Test: every UI action maps to a registry id; no command is UI-only. *(tests: `every_ui_action_maps_to_a_registry_id` (crates/ui-egui/src/action_tests.rs), `the_editors_build_the_same_job_as_the_commands` (crates/ui-egui/src/editor_tests.rs))*
- [x] UI tests for the verification rules (architecture §9.1): export is disabled while verification fails; a warning stays visible until the job changes; units, bounding box, machine and dialect are shown. *(tests: `export_is_disabled_while_verification_fails`, `a_warning_stays_visible_until_the_job_changes`, `units_bounding_box_machine_and_dialect_are_shown` (crates/ui-egui/src/bottom_tests.rs))*
- [x] 1 M-segment toolpath preview at ≥ 30 fps on the reference GPU (software renderer: ≥ 10 fps at
  fit-to-part). The reference GPU is the owner's development machine, measured by hand with
  `view3d_bench` (CI has no GPU); the software figure is measured at fit-to-part, where the levels
  of detail apply by design (owner decision). *(the owner's measurement of 2026-12-18 at `main`:
  `view3d_bench` (crates/ui-egui/examples/view3d_bench.rs), 1 M segments, NVIDIA RTX 4000 Ada
  Generation Laptop GPU (Vulkan, driver 596.58): 3407 fps at full detail and 4931 fps at
  fit-to-part (level 1), 1920 × 1080; the whole egui frame with the view 2423 fps at 1280 × 800;
  software renderer, lavapipe on 4 cores: 17–20 fps at fit-to-part, 1920 × 1080)*
- [x] Undo/redo round-trips for all M1 ops (property test: random edit sequences, then undo all, returns the original job byte-for-byte). *(tests: `random_edit_sequences_undo_and_redo_byte_for_byte` (crates/engine/src/edit_tests.rs))*

## M2b — UI usability (≈ 238 h)

Blocked by: —

Goal: a desktop app that people who run CNC machines can use without help: an obvious workflow,
short editors that explain their fields, buttons that look like buttons, errors in plain words,
file dialogs and drag-and-drop, selection in the 3D view (the owner's hands-on test,
2026-10-31). M2b sits between M2 and M3: agents take its packages before the open M3 packages.
Every action stays a registry command (architecture §9.1); the visual design, icons and naming
stay PathCraft's own (AGENTS.md rule 8).

M2b.7 (a workflow-guidance strip) was dropped by the owner (#100). M2b.8–M2b.24 are the UI/UX
review's packages UX-1 to UX-17 (2026-11-02; the report is linked from D55–D61, #107–#113), with
the owner's decisions written into them; M2b.25 is the tool library of D58. Once the review's
packages are in, the exit walkthrough is timed and counted again against the review's 47 actions
for the corpus 07 pocket.

| ID | Work package | h | Done |
|---|---|---|---|
| M2b.1 | Visual style: theme, groups, icons | 14 | ✓ #89 (1.2 h) |
| M2b.2 | Ribbon in labelled groups | 10 | ✓ #97 (1.0 h) |
| M2b.3 | Messages tab | 12 | ✓ #91 (1.1 h) |
| M2b.4 | Editors: essential fields first, units, hints, checks | 16 | ✓ #98 (1.1 h) |
| M2b.5 | File dialogs, drag-and-drop, recent files, start screen | 10 | ✓ #94 (0.9 h) |
| M2b.6 | Selection in the 3D view | 18 | ✓ #99 (1.2 h) |
| M2b.8 | Layout guard rails (UX-1) | 8 | ✓ #115 (1.8 h) |
| M2b.9 | Collapsible panels (UX-2, D55) | 8 | ✓ #134 (0.8 h) |
| M2b.10 | Show what exists (UX-3) | 8 | ✓ #118 (1.5 h) |
| M2b.11 | Plain-language messages (UX-4) | 8 | ✓ #117 (1.4 h) |
| M2b.12 | Readable verification (UX-5, D57) | 8 | ✓ #121 (4.0 h) |
| M2b.13 | Failed verification in the view (UX-6) | 12 | ✓ #130 (2.5 h) |
| M2b.14 | Shortcuts, save prompt, named undo, window title (UX-7) | 8 | ✓ #125 (2.7 h) |
| M2b.15 | Choices in words (UX-8) | 8 | ✓ #122 (3.0 h) |
| M2b.16 | Placement (UX-9, D59) | 8 | ✓ #129 (1.2 h) |
| M2b.17 | Job tree, step 1 (UX-10, D56) | 16 | ✓ #131 (2.6 h) |
| M2b.18 | Job tree, step 2: placeholders that only navigate (UX-11, D56) | 8 | ✓ #140 (1.3 h) |
| M2b.19 | Ribbon slimming (UX-12, D60) | 8 | ✓ #143 (1.2 h) |
| M2b.20 | Editor ergonomics (UX-13) | 8 | ✓ #132 (1.0 h) |
| M2b.21 | Preview readability (UX-14) | 8 | ✓ #144 (0.8 h) |
| M2b.22 | Simulation bar (UX-15) | 8 | ✓ #142 (1.5 h) |
| M2b.23 | Export feedback (UX-16, D61) | 6 | ✓ #141 (0.8 h) |
| M2b.24 | Accessibility (UX-17) | 8 | ✓ #133 (1.0 h) |
| M2b.25 | Persistent tool library with demo tools (D58) | 12 | ✓ #119 (2.5 h) |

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

## M2c — UI review 2 (≈ 82 h)

Blocked by: —

Goal: the owner's second UI review (2026-11-03) built in, before the open M3 packages as M2b
was. One name per item, a stock entered by its size, editors without redundant buttons, a job
tree that structures the work and reorders operations by dragging, a ribbon of buttons only,
program preferences, and an inspector that shows the job when nothing is selected. Every action
stays a registry command (architecture §9.1). Review points that come after this list go into
the next review iteration. Two bugs of the review are `chore:` fixes outside the packages (the
fold chevron of a selected tree row, the bottom panel's height per tab).

| ID | Work package | h | Done |
|---|---|---|---|
| M2c.1 | One name per item: the id is the name the UI shows ("Name"), unique per kind and free of characters that break file names; renaming updates every reference in one `job.edit` (one undo step); a setup's optional `name` is not shown (removing it from the format is the owner's decision) | 8 | ✓ #164 (1.5 h) |
| M2c.2 | Editor buttons: no *Revert*; a new item's editor has *Add* and *Cancel*, an existing item's *Apply* and *Cancel* (discards what is not applied) | 3 | ✓ #158 (1.6 h) |
| M2c.3 | Stock by its size: the stock editor takes X, Y and Z sizes and where the part sits in it (the placement presets) or the part's box plus margins (`from_part`), never min/max coordinates; the work offset register moves from the stock to the setup's Origin, default G54, under Advanced | 8 | ✓ #163 (1.0 h) |
| M2c.4 | Preferences: a dialog for tooltip behaviour, the default machine and material of a new job and the default folders, kept in the settings directory beside `ui.json` (a new settings file, additive) | 8 | ✓ #160 (2.5 h) |
| M2c.5 | Inch display: lengths shown and typed in inches as a preference (every field, unit labels, the status bar), the job still in mm (architecture §3) | 12 | ✓ #185 (1.1 h) |
| M2c.6 | Job tree structure: top-level nodes (Machine, Tools, Parts, the setups) as headings; under a setup its properties (stock, origin, workholding, clearance) in one group and its operations in a section of their own | 6 | ✓ #162 (1.7 h) |
| M2c.7 | Reorder by dragging: operations dragged within their setup in the job tree, a bin on the hovered or selected row to delete (undoable, no prompt), Alt+Up/Down and Delete on the keyboard; the ribbon's Order group goes | 8 | ✓ #165 (1.1 h) |
| M2c.8 | Placement picker: the part's placement presets as a 3×3 picker drawn as the stock seen from above (like the origin picker) with top, centre and bottom for Z, in place of nine text buttons | 5 | ✓ #159 (2.5 h) |
| M2c.9 | A ribbon of buttons: no input fields, drop-downs or checkboxes in it; the machine is chosen on the Machine node, a file's units (inches) at import and in the part's inspector, the typed-path fields go (the UI tests use the fake file dialog) | 6 | ✓ #161 (3.2 h) |
| M2c.10 | One setup stays quiet: a new job has its setup from the start, and the job tree shows the setup level only once there are two; the rest of the UI says "setup" only then | 8 | ✓ #184 (1.9 h) |
| M2c.11 | Nothing selected: a click into empty space in the job tree or the 3D view clears the selection, and the inspector shows the job's overview (name, machine, parts, setups, each program's state) | 4 | ✓ #166 (1.2 h) |
| M2c.12 | Selection filter (owner, 2026-12-06): while an operation's geometry is chosen (M2d.1), the mode's banner shows one chip per kind that operation can use (contours, circles, later STEP faces and edges), all on at the start; a chip switched off leaves its kind out of the click and the hover. With one usable kind, no chip. Outside the geometry mode there is no filter: the pick rules of M2b.6 decide | 6 | ✓ #182 (1.4 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id` and the byte-identical pocket script pass.
- [ ] The owner's walkthrough of the review's points, signed off in the pull request that closes M2c.

## M2d — UI review 3 (≈ 58 h)

Blocked by: —

Goal: the owner's third UI review (2026-11-04), before M2c's last packages: geometry selection
first (the owner's priority: an operation's contours are chosen in the 3D view, never typed),
then a quieter ribbon and inspector, an operation switched on and off from the job tree, the
changed values of an editor marked where they are, and a tool library that lives in files and
in the operations that use it rather than in the job tree. Every action stays a registry command
(architecture §9.1).

| ID | Work package | h | Done |
|---|---|---|---|
| M2d.1 | Geometry selection mode: *Select geometry* in an operation's editor starts a mode in the 3D view in which a click on a contour adds it to the operation's selection and a click on a selected one removes it, the selected ones drawn in the accent; *Done* and *Cancel* end it (Escape cancels); the editor shows what is selected (a short list or a count), never a typed list of numbers; applied with the editor's Apply, one undo step. While this mode is on, the banner's chips choose among the kinds the operation can use (M2c.12) | 10 | ✓ #174 (1.9 h) |
| M2d.2 | The cut region while choosing: the area an operation would cut (a pocket's region, a profile's side) shaded in the 3D view while its geometry is chosen, from a read-only engine command | 8 | ✓ #179 (1.4 h) |
| M2d.3 | A quieter ribbon and inspector: notes under buttons and fields (e.g. *New job*'s machine, *Import*'s formats) go into tooltips; no *Show parts* or other ribbon buttons that only select a job tree node | 4 | ✓ #183 (1.8 h) |
| M2d.4 | Switch an operation on and off from the job tree: an eye beside the bin; switched off, the operation is hidden in the 3D view at once and its setup is out of date, so export runs the "Program out of date – recalculate?" prompt (D61) and the exported program is one the oracle verified without it; the switch leaves the inspector | 5 | ✓ #175 (1.8 h) |
| M2d.5 | Changed values marked where they are: a changed field is tinted with a dot and its tooltip names the saved value; the editor's status stays in its footer only | 5 | ✓ #177 (1.1 h) |
| M2d.6 | Short editor buttons: *Apply*, *Cancel* and *Delete* (the bin's command, undoable) shown in the footer; their accessibility names stay specific ("Apply operation") so editors side by side and the tests keep them apart | 3 | ✓ #180 (1.0 h) |
| M2d.7 | Tool library files: *Import library…* (merging, asking on clashing ids) and *Export library…*; a library tool's T number is optional (`pathcraft.tools/1`, additive); a job's tools have unique T numbers, and a tool copied into a job keeps its number if it is free there and gets the next free one otherwise | 8 | ✓ #176 (1.8 h) |
| M2d.8 | Library tools beside the job's: the job tree's library node goes; a job tool copied from the library shows whether it still matches its library entry ("linked"), was changed in the job, or is not in the library; the library is browsed where a tool is chosen and managed in a library window (tools stay copied into the job, D58) | 8 | ✓ #178 (1.3 h) |
| M2d.9 | Feeds and speeds against the library: where an operation's values differ from its library tool's preset for the stock material, *Load from library* and *Save to library* beside them (saving writes the user's library, outside the job's undo, after a confirmation); hidden where they match | 7 | ✓ #181 (1.1 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id` and the byte-identical pocket script pass.
- [ ] The owner's walkthrough of the review's points, signed off in the pull request that closes M2d.

## M2e — Simulation playback review and part transforms (≈ 107 h)

Blocked by: —

Goal: the owner's review of simulation playback (2026-11-09, on `corpus/17-hemisphere-r25`),
taken before the open M4 packages. Playback was choppy, the stock often stopped and changed only
on *Refresh stock*, the text under the play button flickered, and the speed was given in steps
per second. The fixes: the stock advanced from where it is by the moves played, never swept
again from the program start; machine time played at 1× to 100×; and a stable bar. The stock
shown stays the oracle's (architecture §9.1).

Added by the owner (2026-11-09): **part transforms**. A part's transform was typed as a matrix;
the common changes become commands and ribbon buttons, and moving and turning a part becomes a
mode in the 3D view. They are worked out in the selected setup's workpiece frame (rule 7), a
turn by a multiple of 90° and a mirror give an exact matrix, a drawing keeps to the transforms
it allows (architecture §3), and each change is one `job.edit`, one undo step. The transform
belongs to the job, so it moves the part in every setup.

| ID | Work package | h | Done |
|---|---|---|---|
| M2e.1 | Oracle: a resumable stock simulation (`StockPlayer`: advance to a line, the stock, the cells changed since the last read, cloned for keyframes), bit for bit the stock of `stock_snapshots` (#202; D33: the oracle-only session the owner assigned; lands before M2e.2) | 12 | ✓ #204 (2 h) |
| M2e.2 | Playback on the resumable stock: the engine keeps a player per playback with keyframes to seek back from; the view advances it within a per-frame budget and rewrites only the changed part of the stock mesh; the stock follows the tool without *Refresh stock* (after M2e.1) | 12 | ✓ #207 (2.2 h) |
| M2e.3 | Playback in machine time: each step's duration from the cycle-time model (M4.10), speeds 1×, 2×, 5×, 10×, 20×, 50× and 100×, the tool moving smoothly within a move, the bar showing elapsed and total machine time | 6 | ✓ #206 (1.9 h) |
| M2e.4 | The playback bar's text stays still: the cause of the flicker under the play button found and fixed, with a test over frames | 2 | ✓ #205 (1.5 h) |
| M2e.5 | `part.transform`: a part's transform changed by steps (move, turn about an axis through a pivot, mirror in a plane, uniform scale about a pivot, lay flat: a direction turned to face down) given in the selected setup's workpiece frame or the job frame; exact at multiples of 90°, moves on the placement grid; a drawing's disallowed step is `unsupported`; CLI and MCP | 8 | ✓ #208 (0.7 h) |
| M2e.6 | An *Arrange* group on the Geometry tab, buttons only: turn the selected part 90° about X, Y or Z, mirror it in X or Y, and *Lay flat*, a mode in which a click on a face of the part turns that face down (Escape cancels); each a `part.transform`, disabled with the reason when no part is selected or the part is a drawing that cannot take it (after M2e.5) | 8 | ✓ #219 (1.8 h) |
| M2e.7 | Move and turn in the 3D view: a mode with handles along and about the workpiece frame's axes, a ghost of the part while dragging, snapping to the stock's sides and centre, a grid and 15°; *Done* applies one `part.transform`, *Cancel* and Escape change nothing (after M2e.5) | 14 | ✓ #222 (1.2 h) |
| M2e.8 | Long commands off the UI thread (the owner, 2026-11-11): Calculate, Export and the `sim.stock` that opens a playback run on the app's engine thread, in order with every other command; frames keep drawing, the strip shows what runs and for how long, actions that run a command are disabled with the reason, the control channel's commands wait; results byte-identical to the synchronous path | 6 | ✓ #211 (1.5 h) |
| M2e.9 | Cancel and imports off the UI thread (the owner, 2026-11-11): a cancellation token checked between and inside the generator's long steps and the STEP tessellation, `cancelled` changing nothing and writing nothing; the job tree greyed under an overlay with what runs, its time and *Cancel*, honest about the verification it waits for; `part.import` and the `view.scene` after it on the engine thread from every place the UI imports; `ui.cancel` on the control channel | 12 | ✓ #212 (1.9 h) |
| M2e.10 | `rest::pieces` by row crossings (the owner, 2026-11-11): each sample row's boundary crossings computed once and sorted, a sample inside when an odd number lie right of it, the same decisions as the point test per sample; an arc above or below a row passed over before its angles are computed; results byte-identical | 4 | ✓ #214 (1.3 h) |
| M2e.11 | No whole run twice (the owner, 2026-11-11): the engine session keeps the last judged run per job source and setup, keyed by everything it depends on (the job, its source, the setup, the machine, the part files' content), and `job.run` (Export after Calculate), `sim.render_png` and `sim.stock` reuse it on identical inputs instead of running strategy, post and oracle again; imported parts are kept by file content, format, units and placement, so a command does not import them again; results byte-identical to a fresh run, any edit a miss | 6 | ✓ #215 (1.5 h) |
| M2e.12 | Generators on several cores (the owner, 2026-11-11): rayon behind a default-on `parallel` feature of the strategies (native targets only; wasm32 runs the same loops in order), used only as an order-preserving map: drop-cutter raster passes, the waterline's net and levels, Z-level faces and rest sections after the sequential material chain; budgets, counts and the order of paths taken in order afterwards; results byte-identical on 1, 2 and 8 threads and to the sequential path | 10 | ✓ #216 (1.3 h) |
| M2e.13 | Plan only what an edit reaches (the owner, 2026-11-12): the engine session keeps each operation's strategy plan, keyed by everything its strategy reads (the operation's kind, every field of its resolved context: tool, stock, WCS, heights, `safe_z`, selection; its part's file hash, format, units and placement; for an operation that reads the in-process material, the keys of the operations before it), so after an edit only the operations it reaches plan again while linking, post and oracle run on the whole program; bounded, errors and interrupted plans never kept; results byte-identical to a fresh session | 7 | ✓ #218 (1.6 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; M2e.1's player matches `stock_snapshots` bit for bit at many points of every corpus job.
- [ ] `part.transform` round-trips: a step and its inverse return the job's transform exactly for turns by multiples of 90°, mirrors and moves on the grid; every UI transform action runs only `part.transform` (`every_ui_action_maps_to_a_registry_id`).
- [ ] The owner's walkthrough of the review's points on `17-hemisphere-r25`, signed off in the pull request that closes M2e.

## M2f — One role per UI area (≈ 30 h)

Blocked by: —

Goal: the owner's rules for the window's areas (D62, decided 2026-11-12): each area has one role,
each fact one home, and each action one home with the same secondary routes for every action.
The **ribbon** holds tools and never shows the job's state (the state only enables tools and picks
the one accent button); every new element starts there. The **job tree** shows the job's elements
with their state and edits only structure: select, fold, delete, reorder, switch on and off. The
**inspector** shows and changes the selected element only, its entry in the user's tool library
included. The **status bar** holds the job-wide context and state. Secondary routes are an
action's key, a context menu on what it acts on (a tree row, the 3D view), the 3D view's empty
state (which keeps saying why the canvas shows what it shows) and what points somewhere, which
selects; each runs the home button's code under its name. Each package writes its part of the rules
into architecture §9.1 as it lands. Every action stays a registry command.

| ID | Work package | h | Done |
|---|---|---|---|
| M2f.1 | A ribbon without the job's state: the strip keeps *Calculate all* only, the job's status (and the command running) moves to the status bar; the Simulation tab's Verification group goes (its *Open the Verify tab* only navigates; the Program node keeps it); the Export tab's state lines, its last export and its inline *Calculate setup* go (the export toast and the Messages tab report an export, the disabled button's tooltip and the status bar why it is locked); the status bar's *Calculate* goes (the status bar does nothing); architecture §9.1 gains the area table and the ribbon's and status bar's rules | 5 | ✓ #224 (0.4 h) |
| M2f.2 | Delete in the job tree: a bin and the Delete key on every tool, part, setup and operation row (none on the Job, the Machine and a Program), one command, one undo step, no question; the ribbon's *Remove setup* and the editors' footer *Delete* go | 5 | ✓ #224 (0.8 h) |
| M2f.3 | The Job node: the job's name as the tree's first row; a click into empty space and Escape select it; its inspector is the job's own editor (its name); the overview of machine, parts, setups, programs and the next step goes from the inspector (the tree's rows and placeholders show them) | 4 | ✓ #224 (0.1 h) |
| M2f.4 | An inspector of the selected element: a collection's heading (Tools, Parts, Operations) shows its name and count, no list and no *Open tool library…* (what the texts said goes into tooltips); the Program's inspector shows its state, files and why export is locked, without *Calculate program* and *Export program…* (the ribbon's tools), keeping its links to the G-code and Verify tabs | 4 | ✓ #224 (0.2 h) |
| M2f.5 | Context menus: a right click on a job tree row, on a part or a toolpath in the 3D view, offers the actions of that thing's homes (its delete, switch, run-order moves; on a collection's heading or a part, the ribbon's buttons that create in it), each under its home button's name and running its code; disabled entries with the reason, as their buttons | 8 | ✓ #224 (0.9 h) |
| M2f.6 | The areas checked: `actions.rs` names each action's home area and its secondary routes; `action_tests.rs` fails when a button stands outside its home or a secondary route offers an action without a home button, and when the ribbon draws a status line; *Simulate* keeps its one home in the 3D view and the ribbon's Simulation tab goes (the owner, 2026-11-12) | 4 | ✓ #224 (2.0 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id`, M2f.6's area check and the byte-identical pocket script pass.
- [ ] The owner's walkthrough of the areas, signed off in the pull request that closes M2f.

## M2g — UI review 4 (≈ 94 h)

Blocked by: —

Goal: the owner's review of 2026-12-04 on `corpus/17-hemisphere-r25` (D77), taken before the
open M5 packages.

- **Hiding vs. switching off.** The eye means shown in the 3D view, for operations, parts, the
  stock and the tree's groups alike (a group's eye hides its rows, each keeping its own; the 3D
  view's header has no Part and Stock checkboxes). It is view state, not the job's: no undo
  step, no status change. Whether an operation
  is in the program is a switch of its own, the operation's `enabled` (this replaces M2d.4's
  eye).
- **Out of date.** A change marks out of date only the operations whose plan it changes, and
  the setup's program as needing verification.
- **Bins.** Every row's bin is shown, dimmed until the row is hovered or selected.
- **The inspector.** *Reset all* and *Close* replace *Cancel*; *Close* with unapplied changes
  asks *Apply* or *Discard* (this replaces M2c.2's "no Revert"). Each changed field has a reset
  to its last applied value. *Apply* and *Reset all* show only while there are unapplied
  changes; a new item's *Add* always shows.
- **Selection.** The selected part's body is highlighted, not only its box. A selection is one
  state, shown in the job tree and in the 3D view both ways.
- **Lay flat.** The candidates are the facets of the part's convex hull that the part rests on
  stably, highlighted under the pointer. The behaviour is like OrcaSlicer's, built clean-room
  from the geometry literature; OrcaSlicer's source is AGPL and not read.
- **Linking.** Short gaps are linked with keep-down feed moves along the drop-cutter surface
  (architecture §3): raster finishing across a steep band, and waterline from level to level.
  On the hemisphere, raster finishing retracted 84 times inside the part and waterline 27 times
  between levels; those links stay down. New profile operations keep down too, from one level
  of a closed loop to the next (the owner, 2026-12-06). The rapid policy stays strict;
  `minimum` retract is M2h's (M2h.15, M2h.16).
- **Program bar.** The calculation, verification, simulation and export controls become one
  program bar. It is designed in a proposal the owner approves before it is built, and checked
  against D62's areas.

| ID | Work package | h | Done |
|---|---|---|---|
| M2g.1 | Keep-down links (`retract: keep_down`, architecture §3): between two chains of a drop-cutter or waterline toolpath, a link no longer than its budget (from the tool's diameter) follows the drop-cutter surface of the part plus its allowance, as feed moves at the cut feed within the machine's limits. It is never a straight chord across a convex surface. Descents into uncut material stay within the tool's ramp limit, else the link is a full retract. Waterline levels start near the previous level's end. The UI's new drop-cutter, waterline and profile operations (profile: the owner, 2026-12-06; a profile stays down between the levels of a closed loop) and `17-hemisphere-r25` use it; the schema's default stays `full`. The golden is reviewed, the oracle judges the links like cuts, and the retracts and cycle time are measured before and after | 12 | ✓ #354 (1.8 h) |
| M2g.2 | The eye only hides: the eye of an operation's and a part's row hides or shows its toolpath or part in the 3D view and changes no status, undo step or job file. An *In program* switch on the operation's row (only there, owner 2026-12-06) runs the `op.update` of `enabled` as M2d.4's eye did. The context menus offer both, and the keys stay one each, named in the tooltips | 8 | ✓ #353 (1.0 h) |
| M2g.3 | Precise out-of-date: the engine says, for the job as it stands, which operations' plans the session's plan cache does not hold (M2e.13's keys). Only those show *out of date*; the setup's program shows *to verify* when only the posted and verified program is stale. Switching off an operation leaves those before it and those that do not read the material as they were | 6 | ✓ #357 (1.6 h) |
| M2g.4 | Bins always shown: every row's bin is drawn dimmed, at full strength while its row is hovered or selected, hidden while dragging as now, with room kept between the eye or switch and the bin | 2 | ✓ #356 (0.9 h) |
| M2g.5 | The inspector's footer: *Apply* (*Add*), *Reset all* and *Close*. *Close* with unapplied changes asks *Apply*, *Discard* or keep editing. Each highlighted field has a reset arrow beside it that returns it to its last applied value, form-local with no command; its tooltip names the value | 6 | ✓ #352 (1.5 h) |
| M2g.6 | Selection shown on the body: the selected part's body is tinted and outlined in the 3D view, and the hovered one lighter. A part or operation selected in the job tree is the view's selection and the other way round, one selection state for both | 6 | ✓ #349 (1.0 h) |
| M2g.7 | Lay flat on hull facets: the part's convex hull (`geom`, its `//! Source:` named), near-coplanar facets merged within an angle tolerance. A facet is offered where the part's centre of mass projects inside it with a margin, ranked by area. The mode highlights the offered facets and the one under the pointer, and a click lays it down through `part.transform`'s lay-flat step. Tests on a cube, a cylinder, a wedge and an L-shaped part | 10 | ✓ #348 (1.2 h) |
| M2g.8 | Slope ranges shown: a drop-cutter or waterline operation limited to slopes shows its range ("steeper than 45°") in its row text, its inspector and the 3D view's legend | 2 | ✓ #358 (0.6 h) |
| M2g.9 | The program bar, a proposal: one bar for the selected setup's program (state, *Calculate*, verdict, *Simulate*, *Export*), placed and checked against D62's areas, with mockups drawn by the UI harness. No code lands; the owner approves it or changes it in the pull request | 4 | ✓ #351 (0.3 h) |
| M2g.10 | The program bar built as the owner approved it in M2g.9, the controls it replaces removed from their old places, `actions.rs`' homes updated (after M2g.9) | 10 | ✓ #432 (1.3 h) |
| M2g.11 | The view cube and its clicks (the owner, 2026-12-06: merged with the triad in the canvas's top-left corner, Z always up, no perspective): a cube drawn in code in the workpiece frame's axes (rule 7), the triad's X, Y and Z arrows from its centre under it, its faces named Top, Bottom, Front, Rear, Left and Right, hidden while turned away. Each of its 6 faces, 12 edges and 8 corners looks from there and fits, corners over edges over faces; the one under the pointer is highlighted and its tooltip names the view and its axes. Each is an AccessKit button by its name (*Top front*, *Bottom rear left*); *Top*, *Front*, *Right* and *Iso* (the top front right corner) keep their names and keys, and their buttons leave the row. `triad_rect` grows to the cube's square. Tests: each target's direction and hit point, harness clicks asserting the camera's `eye_dir` | 6 | ✓ #384 (1.6 h) |
| M2g.12 | The cube's arrows and menu (after M2g.11): four arrows turn the view 90° about the frame's Z or tilt it 90° to the top or bottom (no roll arrows: Z stays up, the owner); a move eases over about 150 ms on egui's input time; a menu beside the cube offers *Isometric* (4), *Fit all* (F) and *Fit selection* (the selected part's box or operation's toolpath, disabled with the reason without one; no perspective entry, the owner), and the row's *Fit* goes. Tests: Front then *Turn right* looks from the right, *Tilt up* from the front from the top, a move ends at its target, the fitted boxes, keys F and 1–4 unchanged | 5 | ✓ #396 (1.3 h) |
| M2g.13 | The view's row without its buttons (after M2g.12): the row keeps its heading and *Part* and *Stock*; below a canvas 480 pt wide the cube's arrows and menu show only while the pointer is over its square; the banners keep out of the grown corner at 800 × 600 to 1920 × 1080; `actions.rs`' homes, the area and layout tests, a snapshot screen and the user guide follow, and architecture §9.1's 3D view paragraph says the cube | 3 | ✓ #400 (0.7 h) |
| M2g.14 | The part inspector holds the pose only (the owner, 2026-12-07): position and rotation (the anchor follows in M2g.15, D87), with the part's name and its file's units; the Place group (the picker, *Centre on the stock top*, *Part zero on the origin*) moves to the Geometry ribbon tab, which already holds *Lay flat*, and acts on the selected part, disabled with the reason without one | 4 | ✓ #431 (1.0 h) |
| M2g.15 | A part's pose has an anchor (D87, the owner, 2026-12-07): `parts[].anchor`, additive with the default file zero, a point of the part's own frame (file zero or one of the 27 points of its box in file coordinates); its position is the anchor's place in the job frame and the rotation turns about it; changing the anchor never moves the part. `part.transform` gains `about: "anchor"` and the step `place`, a read-only `part.pose` shows it; the inspector types the position of the anchor and chooses it. The program is built from `transform` alone: a test proves the G-code byte-identical for every anchor, and an anchor change leaves the program verified | 10 | ✓ #435 (5.0 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id`, M2f.6's area check and the byte-identical pocket script pass.
- [ ] On `17-hemisphere-r25` no raster finishing line retracts between two pieces closer than the keep-down budget, and no waterline level retracts to the next; a test counts the retracts.
- [ ] The owner's walkthrough of the review's points, signed off in the pull request that closes M2g.

## M2h — UI review 5 (≈ 82 h)

Blocked by: —

Goal: the owner's review of 2026-12-11, taken before the open M5 packages.

- **Material.** A stock's wood or plastic needs no kind: the kind is optional (additive, D27),
  and a feed preset is found by the closest material, never only by an exact match (the owner,
  2026-12-11).
- **Feeds.** An operation's feeds stay input fields and `feeds` stays required in the format,
  but a new operation's feeds are filled in from its tool: from the preset for the stock's
  material, or else from the tool's own default (the owner, 2026-12-11).
- **Stock.** A cylinder is given in the setup form by its diameter, length and axis (X, Y or
  Z), placed against the part like the box; the format keeps its axis vector (rule 7). *Part
  plus margins* leaves the shape chooser: the size form fills its X, Y and Z from the part's
  box plus one margin (*Fit to part*). A job file with `from_part` still loads and shows (the
  owner, 2026-12-11). Round stock is machined with M6's rotary work, not in 3-axis: a cylinder
  stays refused for planning until then (the owner, 2026-12-11, D117).
- **Lay flat.** Every planar face of the part and every facet of its convex hull is offered,
  hull facets that bridge curved faces included, a curved face never. The stable facets stay
  marked as recommended; an unstable one is offered with the reason, never hidden (the owner,
  2026-12-11).
- **Align.** Placing a part moves from the ribbon to its inspector: *Align with stock* puts the
  part's anchor on the same point of the stock's box. The ribbon keeps one *Align* button that
  opens it (the owner, 2026-12-11).
- **Toolpath display.** Which move classes are drawn is chosen in the job tree, beside the eyes;
  the 3D view's heading row loses its checkboxes and its operations list, and keeps a colour key
  (the owner, 2026-12-11).
- **Waterline.** It may cut only the selected faces, and it may cut each stack of contours down
  to its bottom before the next; level first stays the default (the owner, 2026-12-11).
- **Retract.** `retract: minimum` lifts between two cuts only as high as the material in between
  needs, not to `safe_z` (the owner, 2026-12-11).

| ID | Work package | h | Done |
|---|---|---|---|
| M2h.1 | Shared change: a plastic's and a wood's `kind` optional (`Material`, additive, D27; an absent kind reads as none), and a feed preset without a material, the tool's default (`FeedPreset.material` optional, additive); the schema, the round trip of every old file, `Job::validate` and the tool library format follow | 3 | |
| M2h.2 | Material kind optional in the app: the stock's and the preset's *Wood kind* and *Plastic kind* fields are optional. A preset is found for the stock's material by an exact match first, else a preset of the same class without a kind, else one of the same class with any kind, with an info naming the preset taken; never one of another class. One function serves the new operation's editor (`editors::tool_defaults`) and the tool library's feeds (`library_feeds`), with tests of each step of the order (after M2h.1) | 4 | |
| M2h.3 | Feeds from the tool: when no preset matches the stock's material, a new operation's feeds and steps are filled in from the tool's default preset (M2h.1), its source named ("from flat6's default"); still no value is made up, and a tool with neither leaves the fields empty with a note. The tool library editor adds, changes and removes a tool's default (after M2h.1) | 5 | |
| M2h.6 | The cylinder in the setup form: diameter, length and an axis chosen from X, Y and Z, placed against the part like the box (its centre over the part's, its length along the axis), written as the format's axis vector, centre, radius and length; a cylinder with another axis is shown as it is and refused with the reason. A cylinder entered here is refused for planning with today's reason: round stock needs M6's rotary work (D117) | 4 | |
| M2h.7 | *Fit to part*: *Part plus margins* leaves the stock shape chooser; the size form gets *Fit to part* with one margin, which fills X, Y and Z from the part's box plus the margin on every side. A setup whose file has `from_part` still loads, shows its shape as before and keeps it until the user changes it | 3 | |
| M2h.8 | Lay flat, wider: the candidates are the part's planar faces (its coplanar triangles within a tight angle, a tessellated curved surface's facets never: their neighbours turn by more) and its hull's facets, those that bridge curved faces included (`mesh::hull`). A facet the part rests on stably (`rest_facets`) stays marked as recommended; any other is offered with the reason ("the part would tip over"; for a face inside the hull, that the part rests on other points), never hidden. Tests on a cube, a cylinder, a wedge, an L-shaped part and a part with a pocket | 8 | |
| M2h.9 | *Align with stock* in the part inspector: it moves the part so that its anchor (D87) lies on the same of the 27 points of the stock's box, as one `part.transform` and one undo step. The ribbon's *Place* group (the X/Y and Z pickers and its buttons, `placement.rs`) leaves the Geometry tab; one *Align* button there opens the selected part's inspector at the alignment. `actions.rs`' homes, the action test and the user guide follow | 5 | |
| M2h.10 | *Toolpath display* in the job tree: the move-class toggles of the 3D view's heading row (`view3d/mod.rs`) become a group beside the eyes, and the *Operations shown* list goes (the eyes cover it). The 3D view keeps a colour key of the classes without checkboxes. `actions.rs`' homes and the area test follow | 5 | |
| M2h.11 | Face selections of a 3D part (`geometry.select` `faces`): the faces a selection names (a STEP part's B-rep faces; a mesh's planar faces as M2h.8 finds them, or none) and their picking in the geometry selection mode, with the selection filter's faces chip (M2c.12). Accepted by the job only for the operations that read them; every other kind refuses them. The thread operation's picking from a 3D part's cylindrical faces (M5.53–M5.55, D114) reuses this picking | 8 | |
| M2h.12 | Waterline on selected faces: it cuts only where the cutter touches the selected faces, at every level, and says where a selected face gets no loop (after M2h.11 and M2h.13) | 6 | |
| M2h.13 | Oracle (oracle-only session, D33; assigned by the owner): the reference (`pathcraft-reference`, D36) and the coverage target for a waterline limited to selected faces, so that what it leaves elsewhere is not reported as leftover and a gouge anywhere still is (after M2h.11) | 6 | |
| M2h.14 | Waterline order by region: an option (additive, D27; its field a shared change first) to cut each stack of contours down to its bottom before the next, the stacks those of loops nested level to level; level first stays the default. The retracts and cycle time on `17-hemisphere-r25` measured both ways | 5 | |
| M2h.15 | Oracle (oracle-only session, D33; assigned by the owner): the keep-down rapid policy (`RapidPolicy::KeepDown { clearance }`, oracle.md §3 "Rapid clearance"): a rapid below the clearance plane is judged against the simulated stock with the stated clearance over its swept tool, and any closer stock is `rapid_contact`; its clearance value is the owner's. A defect just inside the clearance is still reported | 8 | |
| M2h.16 | `retract: minimum` (`crates/linking`): between two cuts the tool lifts only to the lowest height clear of the material in between plus the policy's clearance, swept over the dog-leg of the rapid, instead of `safe_z`; checked as any link, and full retract where it cannot be shown clear. It relies on the oracle's keep-down rapid policy (M2h.15) and on the in-process material for the height (after M2h.15) | 12 | |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id`, M2f.6's area check and the byte-identical pocket script pass.
- [ ] A feed preset is found by the closest material: an exact kind wins over a preset of the same class, and one of the same class without a kind over one with any kind (M2h.2's tests).
- [ ] A job file of every older form (a kind on every material, `from_part` stock, no default preset) loads and plans as before.
- [ ] On `17-hemisphere-r25` with `retract: minimum`, no move retracts to `safe_z` between two cuts where the material between them is lower, and the oracle passes it.
- [ ] The owner's walkthrough of the review's points, signed off in the pull request that closes M2h.

## M2i — UI review 6 (≈ 59 h)

Blocked by: —

Goal: the owner's review of 2026-12-13: closing a job, the toolpath display, the tool library
and the preferences.

- **Close job.** The Job tab closes the open job, after the prompt that *New* and *Open* show
  for unsaved edits, back to the start screen; `job.close` is the command (the owner,
  2026-12-13).
- **Toolpath display.** The 3D view's colour key is the switch: each move class's entry shows
  or hides that class, a hidden one dimmed; the job tree keeps the operations' eyes only, in
  place of M2h.10's group (the owner, 2026-12-13).
- **The tool library is the one source of a job's tools (D119).** A tool is edited in the
  library; the job keeps a copy, which is what it plans from, and the library it came from. On
  opening a job, and when a library changes while it is open, the app refreshes its linked
  tools from their library: a notice names each tool and each field that changed, the refresh
  is one undo step, and the job shows as changed until it is saved. Editing a linked tool in a
  job edits the library tool; *Detach from library* makes a tool the job's alone. A library
  missing on another computer leaves the job on its own copies, with a notice. The CLI and MCP
  plan from the job file alone, and `tools.sync` refreshes on request: one job file gives one
  program on every computer, which verification and its receipts (D104) rely on. A live link
  without the copy was rejected for that reason (the owner, 2026-12-13).
- **Several libraries.** The libraries are files in the configuration folder's
  `tool-libraries/`, beside the other settings; import and export move them elsewhere. Today's
  `tools.json` becomes the first, copied once with a notice, the old file kept. A job lists the
  libraries it uses, and a new job starts with the default ones of the preferences (the owner,
  2026-12-13).
- **The library window.** Not modal. On the left the libraries, each tool kind under them and
  the user's own folders under a kind; in the middle the tools of the selection, sortable and
  searchable; on the right every value of the tool shown, editable, with a dimension drawing
  drawn in code from the tool's own values (rule 8), the field under the pointer and its
  dimension highlighted together; below it the feeds and speeds per material. The job tree's
  *Tools* lists the job's tools under the library each comes from, and under *Not in a
  library*; a library's row opens the window. Only the job's tools are in the tree, so a long
  library does not make it long (the owner, 2026-12-13).
- **Preferences (D120).** In groups as the library window, with a search; the *Tool
  libraries* group lists the libraries, the defaults of a new job and the folder, with *Open
  folder*. A preference changes how the app behaves and what it shows; it may set a default a
  new job or operation starts with, which is then the job's own value, and it never changes how
  a job becomes G-code: that is the job's and the machine definition's (the owner,
  2026-12-13). Added: autosave and recovery, the defaults of new operations and those of a
  new job; the rest of the review's list (export naming, the 3D view's navigation and look, the
  theme, the simulation, performance, finer units) waits ("Open").

| ID | Work package | h | Done |
|---|---|---|---|
| M2i.1 | *Close job*: the `job.close` command (registered, its `docs()` examples; `discard: true` as `job.new` takes it, unsaved edits refused without it), no job open after it; the Job tab's *Close job* beside *New job*, with the prompt for unsaved edits, back to the start screen; the action test and architecture §9.1's files paragraph follow | 2 | ✓ #581 (1.0 h) |
| M2i.2 | The colour key as the switch: each class's entry of the 3D view's key shows or hides it (dimmed and struck through when hidden, the tooltip saying what a click does), the key foldable to one chip; M2h.10's *Toolpath display* group leaves the job tree, which keeps the eyes; `actions.rs`' homes and the area test follow | 3 | ✓ #586 (0.3 h) |
| M2i.3 | Shared change (additive, D27): a library file's optional `name`; a library tool's optional `group` (the user's folder under its kind); a job tool's optional `library` (the library it came from); a job's optional `libraries` (the libraries it uses); the schemas, the round trip of every old file and the validators follow | 3 | ✓ #585 (1.1 h) |
| M2i.4 | The tool drawing: a widget drawn from a tool's own values to scale (the cutter's profile, flute length, shank, stickout, the holder's sections), its dimensions labelled; hovering a field highlights its dimension and the reverse; in the library window and the job tool's inspector; tests on every cutter kind (after M2i.3) | 5 | ✓ #588 (2.0 h) |
| M2i.5 | The library window: not modal; the libraries, the kinds and the user's folders on the left with their counts, the tools of the selection in a sortable, searchable list, every value of the tool editable (*Apply* and *Reset*, checked by `tools.check` before it is stored), the drawing (M2i.4), the feeds and speeds per material in a table below; *Add* by kind, *Duplicate*, *Delete*, *Add to job*, *Import*, *Export* (after M2i.4) | 10 | ✓ #591 (3.0 h) |
| M2i.6 | Several libraries (D119): the configuration folder's `tool-libraries/`, each file read and checked by `tools.load` and `tools.check`; `tools.json` copied once into it with a notice, the old file kept; the libraries listed by the engine for the CLI and MCP; `tools.sync`, which refreshes a job's linked tools from their libraries and returns each change as an info (after M2i.3) | 6 | ✓ #592 (2.5 h) |
| M2i.7 | The library as the one source in the app (D119): the refresh on opening a job and on a library's change (a notice per tool and field, one undo step, the job changed until saved); editing a linked tool edits the library tool; *Detach from library*; a missing library's notice; *Update library tool* and *Reset from library* go; a test that `job.run` on the saved job file gives the same program before and after its library changes (after M2i.6) | 6 | ✓ #597 (4.0 h) |
| M2i.8 | The job tree's *Tools* by library: the job's tools under the library each names and under *Not in a library*, a library's row opening the window at it; the Tool choice offers the job's libraries (after M2i.6) | 4 | ✓ #598 (3.0 h) |
| M2i.9 | Preferences in groups with a search (General, Appearance, Units, New jobs, Tool libraries, Machines, Files and folders); the *Tool libraries* group: the list (add, remove, order), the default libraries of a new job, the folder with *Open folder* (after M2i.6) | 5 | ✓ #600 (3.0 h) |
| M2i.10 | Autosave and recovery: an interval in the preferences, the open job's state written beside the settings (never over its file), and on the next start after a crash the offer to recover it, with what it holds and when it was written | 6 | ✓ #590 (2.5 h) |
| M2i.11 | Defaults of new operations in the preferences (D120): retract policy, leads, allowances, the step-over as a share of the tool's diameter; a new operation's editor starts from them, each field's note naming the source; the job holds the values | 5 | ✓ #589 (1.7 h) |
| M2i.12 | Defaults of a new job: where the origin goes on the stock, *Fit to part*'s margin, and whether the start screen opens the last job | 4 | ✓ #593 (1.2 h) |

Exit criteria:
- [ ] Each package's behaviour has its tests; `every_ui_action_maps_to_a_registry_id` and M2f.6's area check pass (`every_button_stands_in_its_home_area`, `the_placed_actions_have_their_homes`).
- [ ] A job file and a library file of every older form load as before; `tools.json` is carried into `tool-libraries/` once and stays where it was (`corpus_jobs_read_and_write_without_the_new_fields`, `old_library_files_read_and_write_without_the_new_fields`, `the_old_tools_json_is_copied_once_with_a_notice_and_kept`).
- [ ] A change of a library tool reaches a reopened job only with a notice naming the tool and each field, as one undo step; `job.run` from the CLI on the saved job file gives the same program before and after the library changed (`opening_a_job_refreshes_its_tools_from_their_library`, `job_run_gives_the_same_program_before_and_after_the_library_changes`).
- [ ] No preference changes a program: the corpus jobs give byte-identical G-code under non-default preferences (D120).
- [ ] The owner's walkthrough of the review's points, signed off in the pull request that closes M2i.

## M2j — Machining picked faces (≈ 107 h)

Blocked by: —

Goal: the owner machines a STEP part by picking in the 3D view (2026-12-16): a pocket from the
pocket's faces, a profile with tabs around the part's outline, and a chamfer of each size from
the model's chamfer faces. The owner's test part is a tealight star (an 18 mm plate with a star
outline, a 4 mm × 45° chamfer on the outline's top edge, a Ø60 × 15 mm centre pocket with a
1 mm × 45° chamfer at its edge); the owner's test waits for this milestone.

- **Faces for 2.5D operations.** `profile`, `pocket` and `chamfer` take a `faces` selection of a
  3D part (architecture §3 "Face selections"), as the waterline does. Each picked face is read
  against the operation's tool axis in the workpiece frame: a *floor* (flat, facing the tool, at
  one height), a *wall* (parallel to the axis) or a *slope* (facing the tool at one angle), its
  boundary projected along the axis. A face turned away from the tool, or tilted where the
  operation needs it facing the tool, is `unsupported_axis_mode` naming the face, never read as
  if the axis were +Z (rule 7). The contours are the tessellation's, which is also the mesh the
  oracle judges. A mesh part offers its planar faces only, so a cylindrical wall or a conical
  chamfer is picked on a STEP part.
- **Values from the faces (D132).** The faces fill in an operation's `side`, a chamfer's `width`
  and `heights.bottom`, and the user may change them: a value the faces contradict is a warning
  naming the value the faces give, and the operation runs with the user's value; the oracle
  judges the result against the part as always.
- **Pocket (D133).** The picked floors give the region (islands where the part rises inside it) and
  the depth, one floor height per operation (floors at several heights are `unsupported`: one
  operation per height); picked walls are allowed and only widen the oracle's target, and a
  sloped face is refused; material of the part above the floor inside the region (an
  undercut, an inward draft) is an error with its place.
- **Profile (D134).** The picked walls chain into closed loops, the side follows from their
  normals and the bottom from their lowest point; `select: all` on a 3D part is its silhouette,
  the outline seen along the tool axis; tabs as on a drawing. A
  loop that does not close is an error naming the gap; part material beyond the loop on the
  tool's side is an error.
- **Chamfer.** The picked slopes chain into bands: the edge is a band's lower boundary, the width
  its width across the axis, the side from its normals; a tool whose half angle is not the
  face's is a warning naming both. An edge below the stock top, after a facing, is read
  against the part and the in-process material (D136).
- **What the oracle finishes (D135).** A setup whose operations machine one 3D part is judged
  against it (D30), so every gouge is judged as now. The target of the leftover check is the
  picked faces, as for the waterline: leftover elsewhere is `unselected_leftover`. Picking a
  pocket's floor in the app picks the walls bounding it too, so they are its target. The tabs of
  a profile on walls come from the reference's own reading of the walls.
- **Edges (D137).** `select: edges` names a STEP part's B-rep edges by index (an additive format
  change, D27), and a chamfer on picked edges bevels a sharp edge of a model without chamfer
  faces, its width the operation's `width`. The model keeps the sharp edge, so the oracle judges
  such a chamfer against the model with the bevel the job asks for taken off (M2j.15). A mesh
  part has no edges.

| ID | Work package | h | Done |
|---|---|---|---|
| M2j.1 | Shared change: `OpKind::reads_faces` takes `profile`, `pocket` and `chamfer`; `Job::validate` accepts their `faces` selection of a 3D part (no schema change: `faces` exists, and only a refusal is lifted); each strategy refuses it with `unsupported` at `geometry/select` until it reads the faces, naming itself; the engine passes these operations the solid and its faces | 2 | |
| M2j.2 | Shared change: `strategy::picked`, the picked faces of a solid in the workpiece frame: each face classified against the tool axis (floor with its height, wall, slope with its angle; turned away or tilted: `unsupported_axis_mode` naming the face), its boundary loops projected along the axis, walls chained into loops and slopes into bands by their shared edges, and the part's material above a region and beyond a loop. Tests on synthetic meshes: a box with a pocket, a star plate with a chamfer, a drafted wall, an undercut, a face turned away (after M2j.1) | 8 | |
| M2j.3 | Oracle (oracle-only session, D33; assigned by the owner): `reference::faces::target_triangles` counts the face selections of `profile`, `pocket` and `chamfer` as it counts the waterline's, and `reference::tabs` rebuilds the tool-centre loops of a profile on picked walls from the walls, its own reading (D36); leftover on unpicked faces is `unselected_leftover`, and a gouge anywhere and a stretch cut short beside a tab are still reported (after M2j.1) | 8 | |
| M2j.4 | Pocket on picked floors: the region and depth from `strategy::picked`, islands where the part rises, floors at several heights `unsupported`, a sloped face refused, the error for part material above the floor inside the region; a corpus job (after M2j.2; merges after M2j.3) | 6 | |
| M2j.5 | Profile on picked walls, with tabs: the loops, side and bottom from the walls, `all` on a 3D part its silhouette, an open chain an error naming the gap, part material beyond the loop on the tool's side an error; a corpus job (after M2j.2; merges after M2j.3) | 8 | |
| M2j.6 | Chamfer on picked slopes: the edge, width and side from the bands, a tool whose half angle is not the face's a warning naming both, a band of varying width an error at the place; a corpus job (after M2j.2; merges after M2j.3) | 6 | |
| M2j.7 | Chamfer edges below the stock top on a 3D part: the cone above the edge read against the solid and the in-process material, so a facing to the part's top and then the chamfer plan; where something stands within the cone's reach, an error with the place. A drawing keeps the stock-top rule (after M2j.6) | 6 | |
| M2j.8 | The faces for picking: `view.scene` gives each face's kind for the setup's tool axis (floor, wall, slope, turned away), its normal, height or angle, and its neighbours, from `strategy::picked`, so that a front end picks a whole wall loop or chamfer band (after M2j.2) | 4 | |
| M2j.9 | Pocket picking in the geometry selection mode: the faces chip for a pocket on a 3D part; a click on a floor picks it with the walls bounding it; the editor fills in the depth from the floor, which stays editable; a click on a face a pocket cannot use is refused with the reason in the banner (after M2j.4 and M2j.8) | 4 | |
| M2j.10 | Profile picking: a click on a wall picks its whole loop of walls, hovering shows the loop; the editor fills in the side and bottom from the walls, which stay editable, and the tabs as on a drawing (after M2j.5 and M2j.8) | 4 | |
| M2j.11 | Chamfer picking: a click on a slope picks its band, hovering shows the band; the editor fills in the width and side from the band, which stay editable, and warns of a tool whose angle is not the face's. A cone whose facets lie at one angle, up to its tessellation's spread, is a slope in `picked`'s face kinds and so in `view.scene`, so that a part's conical chamfer faces (the star plate's corner cones and its pocket's cone, M2j.12) are offered as a band (after M2j.6 and M2j.8) | 5 | |
| M2j.12 | Corpus: a star plate with a centre pocket, a chamfer on the outline and one at the pocket's edge, written as a STEP file in code (planes, a cylinder, a cone; original, CC0); a job with the pocket, the profile with tabs and both chamfers picked from its faces, its frame declared in `verify_ignore`, verified, with its floors (after M2j.4–M2j.7, M2j.11 and M2j.20) | 5 | |
| M2j.13 | Edges of a STEP part in the import: each B-rep edge with its index, its polyline as the tessellation of its two faces shares it, and its two faces, the order read from the file and independent of the tessellation; `view.scene` gives them (each edge's points and faces) with the file's check value. Tests: a box's 12 edges, a cylinder's, the order stable across tessellation tolerances, the STEP corpus importing as before | 6 | |
| M2j.14 | Shared change: `select: edges` in the format (additive, D27): the entries name a STEP part's edges by M2j.13's index, with the file's check value `faces_sha256`; `OpKind::reads_edges` (`chamfer`); `Job::validate` and the engine check each index against the part's edges (`invalid_job` past them); a mesh part's edges and every other operation's stay `unsupported`; the schema and the round trip of every old file (after M2j.1 and M2j.13) | 3 | |
| M2j.15 | Oracle (oracle-only session, D33; assigned by the owner): the part a chamfer on picked edges is judged against is the model with the bevel the job asks for taken off, derived by `pathcraft-reference` from the job alone (the picked edges, the `width`, the tool's angle; D36), so the bevel is no gouge, a cut past it still is, and a bevel left uncut is leftover (after M2j.14) | 8 | |
| M2j.16 | Chamfer on picked edges: edges where a wall below meets a face above, at the stock top or under D136's rule, chained into closed loops (an open chain `unsupported`, naming its ends); the side from the faces, the width the operation's `width`; the bevel cut as on a drawing's region; a corpus job on a block without chamfer faces (after M2j.6 and M2j.14; merges after M2j.15) | 6 | |
| M2j.17 | Edge picking: the edges chip in the geometry selection mode for a chamfer on a STEP part, the edges drawn and highlighted on hover, a click picking the edge's whole chain round the outline, the width field required (after M2j.8 and M2j.16) | 5 | |
| M2j.18 | Oracle (oracle-only session, D33; assigned by the owner): `reference::tabs` reads a profile's `select: all` on a 3D part as the part's silhouette along Z, the union of its projected triangles with the holes it encloses, built in the reference from the job alone (after M2j.3) | 5 | |
| M2j.19 | Tabs on a silhouette profile: M2j.5's `unsupported` for tabs on a 3D part's silhouette lifted, a corpus job with tabs on a silhouette verified (after M2j.5 and M2j.18) | 1 | |
| M2j.20 | Declared regions (D141): a setup's `verify_ignore`, polygons with an optional `top`, in the format and schema (additive, D27); the engine hands each to the oracle as an ignore region; `invalid_value` at its pointer for a bad polygon; tests that leftover inside a region is excused and reported, and that a gouge inside one is still a block | 5 | |
| M2j.21 | Oracle (oracle-only session, D33; assigned by the owner): oracle.md says a job may declare ignore regions as well as tabs (D141), and the floor on the area of declared regions (oracle.md §5) | 2 | |

Exit criteria:
- [ ] Each package's behaviour has its tests; every refusal (a tool axis other than +Z, a face turned away, an undercut, an open loop of walls) has one, and so has every warning of a value the faces contradict (a side, a width, a bottom, a tool's angle).
- [ ] M2j.12's job plans from its face selections alone and passes the oracle with no gouge; its leftover lies only on unpicked faces, at the tabs and in inside corners the cone cannot reach (`unreachable`).
- [ ] A chamfer on picked edges of a block without chamfer faces passes the oracle with no gouge (M2j.16's corpus job).
- [ ] In the app, each of the four operations is made by picking in the 3D view, the edge chamfer too (an action test each).
- [ ] The owner's run on the tealight star, signed off in the pull request that closes M2j.

## M2k — Send to machine and triangular tabs (≈ 15 h)

Blocked by: —

Goal: the owner's requests from the review of the examples (2026-12-27): the verified program
opened in the user's own G-code sender in one step (D148), and tabs whose section is a triangle,
easier to break off and climbed at feed instead of stepped (D149). M2k.2 is the oracle's (D33)
and lands before M2k.3.

| ID | Work package | h | Done |
|---|---|---|---|
| M2k.1 | Send to machine (D148): a preference for the sender's command line with a `{file}` placeholder (argument splitting without a shell, a missing placeholder an error at the preference), *Send to machine* in the ribbon and the Program's inspector, enabled exactly when *Export* is; the program's bytes as *Export* writes them into a file in the cache folder named after the job; the program started directly, a start failure shown with the OS's message; desktop only (no command, no MCP or control-channel method); action tests with a stand-in program that records its argument | 6 | |
| M2k.2 | Oracle (oracle-only session, D33; assigned by the owner): `reference::tabs` reads `tabs.shape: triangle` (D149): the tab's material what a flat end mill leaves with its tip on a triangle on its span, from the bottom at both ends of `width` to `height` at the middle; material cut more than `gouge_mm` below it is a blocking `gouge` (D150), material above it is judged as at a rectangular tab; tests with a correct triangular tab, a flank cut just past `gouge_mm` too low and a tab left rectangular | 4 | |
| M2k.3 | Triangular tabs (D149): `tabs.shape` (`rect` default, `triangle`) in the job, schema regenerated (additive, D27); the profile's stretches climb and descend the flanks at feed below the tab top; flat end mills only, and a flank steeper than the tool's ramp limit refused at `tabs/shape` (D150); the engine passes a triangular tab to the oracle as one; the editor's choice; a corpus job with triangular tabs, verified (after M2k.2) | 5 | |

Exit criteria:
- [ ] *Send to machine* starts the configured program with a file byte-identical to *Export*'s, only for a verified program (action tests), and is reachable from no command.
- [ ] The corpus job with triangular tabs passes the oracle with no gouge, its leftover at the tabs only.

## M2l — The owner's review of the examples and the usability review (≈ 134 h)

Blocked by: —

Goal: the findings of the owner's review of the examples and of a usability review from a hobby
user's view (both 2026-12-27): every built-in example loads and computes or names what it needs,
the app reads at its default 1280×800 window, long calculations show their progress, drawings get
a stock with their thickness, fixtures are edited in the setup, the simulation shows move kinds and
the real tool, every diagnostic with a place can be located, and pocket levels link without
needless retracts. Packages that wait on an owner question name it; M2l.22 is the oracle's (D33)
and lands before M2l.23.

| ID | Work package | h | Done |
|---|---|---|---|
| M2l.1 | Built-in examples: every file a job's `parts[].source.path` names is packed (33 and 37 load), a test loads every built-in example's parts and computes it or gets the error it names; an example whose font is missing is marked so on the start screen with how to set `PATHCRAFT_FONTS_DIR`; the start screen groups examples by kind with a line of their notes; `corpus/README.md` says numbers are package claims and gaps stay reserved; 17's `foot` waterline links `keep_down` | 4 | |
| M2l.2 | The layout at 1280×800: the ribbon's Add buttons carry short labels (or a categorised strip), the bottom panel takes only the height of what it shows until there is a verification, the inspector gets the rest; a snapshot test at 1280×800 shows an operation editor's main section | 5 | |
| M2l.3 | Calculation progress: the busy overlay and the program bar name the stage (planning operation k of n by name, linking, posting, verifying) with a progress bar, and which operations came from the cache | 4 | |
| M2l.4 | Adaptive planning time: the morph field's wall bounds computed once and its outer edges looked up in the existing spatial index; output byte-identical (goldens unchanged), 17's planning time measured before and after | 2 | |
| M2l.5 | Stock for drawings: *Fit to part* on a part without thickness fills X and Y only, keeps the typed thickness and puts the drawing on the top face; the fit margin is kept after *Add*; the stock is drawn while the form is edited | 3 | |
| M2l.6 | Fixtures in the setup inspector: a list of the setup's fixture boxes (name, size and position) with add, edit and remove, drawn in the 3D view, written with the existing format and judged by the existing oracle checks | 7 | |
| M2l.7 | Drill checks before calculation: a tool larger than a selected hole is refused naming both diameters and the contour; the tool chooser offers only tools the operation accepts; the drill editor needs no cut feed, shows the hole-diameter filter outside *Advanced*; advice names no operation that does not exist; new operations are named by their kind | 4 | |
| M2l.8 | Move kinds in the simulation: the post tags each program line with its move class, `sim.stock`'s path carries it (additive, D27), playback colours rapid, feed, plunge, lead and link as the preview does; the hidden-path class no longer shares the rotary class's number | 6 | |
| M2l.9 | The real tool in the simulation: `sim.stock`'s tools carry the cutter's profile sampled from `Tool::radius_at` (additive), playback draws its rings and silhouette for every cutter kind | 4 | |
| M2l.10 | Laser setups play back: on the uncut stock box with the program's path, beam-on moves drawn as burns; the `no_stock_model` explanation no longer blames the stock shape | 3 | |
| M2l.11 | Rotary playback in step with the frame: `sim.advance` runs on the engine thread while tool and path keep moving (49); the region of a rotary stock goes out thinned or in changed tiles so a part of 51's size plays within the app's cell cap | 8 | |
| M2l.12 | Diagnostics with a place: a strategy diagnostic carries an optional point (a shared change first), the engine's `Location` passes it on, *Locate* goes to it (14); coordinates in messages are rounded to the job's display decimals; user text names no decision IDs | 4 | |
| M2l.13 | A setup judged against a fixed model says so: when a setup with `verify_part` fails with gouges, the Verify tab names the fixed model and offers to judge against the drawing (15) | 3 | |
| M2l.14 | A file-dialog fallback: when the native dialog fails, a built-in path prompt opens for import and export | 2 | |
| M2l.15 | Geometry picking: the selection banner's chips read as filters, and the banner offers picking every circle of the clicked one's diameter | 3 | |
| M2l.16 | A quieter editor: the adaptive editor keeps on/off, engagement and stepover in the main section with the allowance, the rest under *Advanced*; *Add 3D* and *Add laser* greyed out with the reason where the job or machine cannot use them; *Duplicate* (Ctrl+D) and *Copy to setup* in the operation's menu | 5 | |
| M2l.17 | A setup's view dims the parts none of its operations or its `verify_part` use (47), and 47's notes name the plug setup | 3 | |
| M2l.18 | The default entry as a preference for new operations; a new pocket on closed regions and a new Z-level roughing default to a helix (D155) at 3°, or the tool's ramp limit where that is lower, of radius half the tool's radius, and to a plunge with an info naming why where that helix does not fit the area's first cut (D164), an operation that takes no helix (`adaptive`, adaptive Z-level, D71) keeps its own entry, open profiles keep plunge; a job's `entry` and the format's default are unchanged | 2 | |
| M2l.19 | A chip-load helper in the feeds section (D154): chip load × flutes × rpm, capped by the machine's spindle range and the machine's feed limits, marked "estimate"; no built-in chip loads, the user types one; no new feed presets until the owner gives their values | 4 | |
| M2l.20 | Pocket and Z-level links within a level: a pocket's finishing passes continue the clearing's chain, a level's pieces link through cleared area without a retract, sliver loops whose material the neighbouring passes remove are left out (08, 18, 20); architecture §3's link rule follows | 12 | |
| M2l.21 | Smoother roughing on the upper levels: adaptive Z-level keeps a level's morphed passes unless they cost more than 30 % more than its cheapest other plan (D152; every level of 17 morphed, its rough about 3.7 % longer), and offset rings grown from the part and clipped to the stock with slivers filtered (18, 20) | 13 | |
| M2l.22 | Oracle (oracle-only session, D33; assigned by the owner): a drill's cone tip in the sweep (D151) and any move in material that is not along the tool axis refused, with tests for a correct hole, a hole cut too deep at the tip and a sideways move in material | 8 | |
| M2l.23 | A drill tool kind (D151): `drill { d, point_angle }` in the tool format (additive, D27), schema regenerated, refused by every operation but `drill`, its depth to the tip; the library's editor and drawing; a corpus job drilling with it, verified (after M2l.22) | 7 | |
| M2l.24 | The control channel's `job.open` and `job.close` refresh the window's workspace, as the user's own actions do | 1 | |
| M2l.25 | Bundled single-line fonts (D153): the nine Hershey SVG fonts committed unmodified from Inkscape's copy of Evil Mad Scientist's distribution, each file's licence read, with their `ATTRIBUTION.md` rows and the Hershey notice; the engine finds them after `PATHCRAFT_FONTS_DIR` on every front end; the licences in every package and the About box; example 36 engraves with a bundled font and runs without a font directory | 4 | |
| M2l.26 | The EMS single-line fonts (D163): for each of the eight besides EMS Elfin, its upstream font's own licence file read; those it confirms as OFL-1.1 committed unmodified, with the upstream copyright lines and Reserved Font Names in `ATTRIBUTION.md` and a filled-in `OFL.txt`, the EMS name checked against the Reserved Font Names; a font whose licence is not confirmed stays out, named in the pull request (after M2l.25) | 3 | |
| M2l.27 | Oracle (oracle-only session, D33; D167, D168): a placement near a wall may move within its own cell, by a check of the facets' half-planes against the cell's square (the wall's position from the part's mesh, along its normal), the material it reaches within `tol.gouge` counting as reachable (D168), combined with today's surface by a minimum and computed only where today's surface excuses leftover; so a hole of the tool's own diameter drilled short is leftover (#245's reproducer), also with the hole tessellated inside the true circle (after M2l.22) | 10 | |

Exit criteria:
- [ ] Every built-in example loads and computes, or names the font or input it needs (the example test of M2l.1).
- [ ] At 1280×800 the ribbon's Add buttons are labelled and an operation editor's main section is visible without scrolling (snapshot test).
- [ ] Every diagnostic that names a point is located by *Locate* (findings tests).
- [ ] Examples 08, 18 and 20 enter each level's area once per connected region, and their goldens verify.

## M2m — The owner's ruler: picked-face raster, projected laser in the app (≈ 103 h)

Blocked by: —

Goal: the findings of a test of the owner's ruler (2026-12-27; a STEP ruler with two sloped
faces and an SVG of its markings): its side slopes finished with a ball end mill on the faces
picked in the 3D view, its markings engraved by a laser projected onto its top and slopes, and
its outline cut out with tabs, each made in the desktop app alone and verified, with the laser's
focus judged against the surface. M2m.6, M2m.7 and M2m.11 are the oracle's (D33), each in an
oracle-only session the owner assigns; M2m.6 lands before M2m.5.

| ID | Work package | h | Done |
|---|---|---|---|
| M2m.1 | Import keeps operations valid: when a part joins a job of one part, the operations that named no part get the existing part's id in the same undo step, and the message says so; importing a second part never fails on "the only part" | 4 | |
| M2m.2 | *Bottom* optional ("part bottom") for profile, pocket and chamfer on a 3D part in the editor, as the job format defaults it; the Verify panel says a ball's engagement is measured above its equator only | 3 | |
| M2m.3 | Lasers in the app: the job's lasers added, edited and removed under *Tools*, copied from the tool library, listed in the job tree; *Add tool* offers a laser on a machine with a laser head | 10 | |
| M2m.4 | Projection in the app: *Project onto* (a 3D part) with the focus tolerance for a laser line and the depth for an engraving, *Focus height* hidden while it is set; a test builds a projected laser job in the app alone and verifies it (after M2m.3) | 7 | |
| M2m.5 | Raster finishing on picked faces: `dropcutter` reads `faces` (additive, D27; the field a shared change first) and keeps a cutter location only where its contact lies on a picked face, faces no pass reaches a warning as in waterline (after M2m.6) | 14 | |
| M2m.6 | Oracle (oracle-only session, D33): the reference takes a raster's picked faces as its target, as for waterline (D135), with a test | 3 | |
| M2m.7 | Oracle (oracle-only session, D33): a projected laser line's focus against the `onto` part's surface, beyond the job's `focus_tolerance` a blocking `focus_off_surface` (D159); injected faults: the focus 2 mm high, 2 mm low, one mark off | 10 | |
| M2m.8 | Slope regions by contact (D160): a slope-limited raster or waterline keeps a cutter position only where its contact with the part lies on a facet in the range, and a contact on the range's border only where the cutter beyond the edge overlaps no stock (D166); goldens of slope-limited jobs re-blessed after review | 8 | |
| M2m.9 | Waterline on shallow faces: an optional `stepover` along the surface (additive, D27) sets the level spacing from each picked face's slope; a faces waterline's bottom defaults to the picked faces' lowest point | 8 | |
| M2m.10 | Laser travel at the highest focus height on the way (D161): the head keeps its focus distance above all material and fixtures, in place of `safe_z`; the laser corpus jobs' cycle times measured before and after | 8 | |
| M2m.11 | Oracle (oracle-only session, D33): stock a through-cut separates from the part is scrap, an info with its area, left out of coverage (D162); `part_not_held` names the operations that cut the stock at the tab's top | 9 | |
| M2m.12 | Session edits on job files from the CLI: `pathcraft-cli call --job <file> -o <file>` opens the job, runs `part.transform`, `op.update` or `job.edit` and saves it | 4 | |
| M2m.13 | A drawing's page as its anchor: `page` (an SVG's viewBox, a DXF's extents; additive, D27) for *Align with stock* | 5 | |
| M2m.14 | A ruler corpus part generated in code (a bar with two sloped faces and a tick drawing): its milling and laser setups as goldens and floors, the slot of a footprint slope region and the focus faults as tests (after M2m.5, M2m.7, M2m.8, M2m.11) | 4 | |
| M2m.15 | Polish: head kinds in the machine list, *Add setup* prefilled from the current setup, a face's tooltip with its kind and slope and *select all faces like this*, the part box's "default" label with several parts, keys outside a field leaving the view alone, `off_part` as a length, relative part paths on *Save as* checked | 6 | |

Exit criteria:
- [ ] The ruler corpus part's slopes are finished by a ball end mill on its picked faces only, and its markings engraved by a projected laser line, each made in the app alone (M2m.4's test and M2m.14's jobs) and verified with 0 blocking findings.
- [ ] A projected laser program with its focus 2 mm off the surface is blocked (M2m.7's injected faults).
- [ ] A slope-limited raster on the ruler leaves the stock beside the part uncut (M2m.8, M2m.14).

## M2n — The app reaches the job format (≈ 45 h)

Blocked by: —

Goal: everything the job and tool formats can say can be said in the desktop app, from the
audit of the app against the formats (2026-12-28), and a job never carries a field that does
nothing. Each package removes its rows of `NOT_IN_APP` in the format-parity test
(`crates/ui-egui/src/editors/tests/format_parity.rs`), which keeps the editors and the formats
in step from then on.

| ID | Work package | h | Done |
|---|---|---|---|
| M2n.1 | A machine editor: a job's inline machine and a library machine edited in the app (spindle range, travel, feeds, axes and heads, dialect), checked by the validator as typed, saved to the library | 12 | |
| M2n.2 | Engraved text in the app: `geometry.text` (the text, font, size, alignment and place) in the engrave editor with the bundled fonts (M2l.25, M2l.26); a text job made in the app says how it is verified (D75) | 6 | |
| M2n.3 | A part's file replaced: *Replace file…* points `source.path` at a revised or moved model, keeps the job's references, carries a picked face of a revised file only where the new file has its exact triangles, and warns of the others, switching off an operation left without a face (D169) | 5 | |
| M2n.4 | The tool holder in the job's and the library's tool editors, so the holder checks (D118, M6.21) run on tools made in the app | 3 | |
| M2n.5 | Floor clearing follows its carving: *Floor clearing* writes `pocket.clears` instead of copying the carving's geometry, bottom and allowance, and an inlay's plug gets its clearing pocket, also from the plug editor (checked by running first: the audit found it by reading) | 6 | |
| M2n.6 | Nesting keep-outs and flaws in the nest editor and in `job.nest` | 4 | |
| M2n.7 | The job's notes (`meta.notes`) in the job's properties | 1 | |
| M2n.8 | A field the operation's kind ignores is an error naming the field and the kind (D165); the corpus and example jobs that carry one cleaned up, their programs unchanged | 5 | |
| M2n.9 | The CLI writes a new job (`job.new` and save from the command line), and `nest` takes the rotations `job.nest` does | 3 | |

Exit criteria:
- [ ] No `NOT_IN_APP` row of the format-parity test names M2n.
- [ ] A job with a field its kind ignores is refused, naming the field (M2n.8's test).
- [ ] A machine made in the app runs a corpus job to a verified program (M2n.1's test).

## M2o — Two-sided parts and inlays from real drawings (≈ 182 h)

Blocked by: —

Goal: the findings of a test of the owner's coaster (2026-12-30, #320; a STEP disc dished on
both sides and an SVG design for a V-carved inlay in each dish floor): the coaster is made as
drawn, as one job of two sides, with no workaround. Real drawings run: their curves stay arcs
(D189), and the reference, the medial axis and the in-process material take them. A part is
turned over by a `flip` setup (D187) whose stock is what the first side left, with its
registration. An inlay below the stock top is carved first with a start depth and the dish cut
through the glued plug (D188); carving from a lowered surface and flush trimming follow for
signs on pocketed surfaces. A cut-out's frame is declared in one entry (D190), a part cut free
without tabs warns (D191), and a drawing's unused Z is named (D192). The order is the test
record's: first what makes real drawings usable at all (M2o.1–M2o.4), which helps every
V-carving user, then the two-sided work (M2o.5–M2o.7), then the inlay below the top. M2o.1,
M2o.6 and M2o.10 are the oracle's (D33), each in an oracle-only session the owner assigns, and
land before the generator packages they judge. The record's wrong result (F14, a drawing
turned face down cut mirrored) is #322's, a `chore:` pull request, and has no package here;
M2o.20 is a follow-up of M2n.6.

| ID | Work package | h | Done |
|---|---|---|---|
| M2o.1 | Oracle (oracle-only session, D33; assigned by the owner; D189): the reference derives a carving of a few thousand outline points within its limits, reading the arcs of M2o.2, or refuses within seconds with the point count and the limit instead of after minutes; the two coaster designs as tests; whether the limit of 4 000 000 faces is still too small with arcs is reported to the owner, and any value is the owner's (after M2o.2; before M2o.21) | 16 | |
| M2o.2 | Shared change (`geom`; D189): a Bézier, an ellipse or a skewed arc as biarcs fitted within the import's 0.001 mm, bounded and checked by property tests against the curve; the SVG import keeps such curves as arcs and its report says how many, no chords; goldens of the drawings it changes re-blessed after review | 10 | |
| M2o.3 | Medial axis on real outlines: the unresolved cases of fitted arcs and of fine polylines that a drawing gives (the coaster's plugs and pocket, 5 of 18 tries in #320), a design that fails today pinned as the test; the error names a remedy (after M2o.2) | 16 | |
| M2o.4 | In-process sections bounded per operation, so a 2D operation after a fine raster in one setup plans instead of ending in `too_large`; where a limit still stops it, the error is at the operation that asked and names a remedy that exists | 8 | |
| M2o.5 | Shared change (`job`; D187), then the engine: a setup's `flip: { of, about }` with `about` `x` or `y` (additive, D27), validated (`of` an earlier setup of the job, table workholding), schemas regenerated; the engine turns the parts for that setup only and plans on the generator's own in-process material of the earlier setup, turned over, as its stock (never the oracle's model, D33); `job.run` of a flipped setup is `unsupported` at `flip` until M2o.6 judges it | 12 | |
| M2o.6 | Oracle (oracle-only session, D33; assigned by the owner; D187): a setup's start stock from the earlier setup's judged stock, turned over about the flip's axis; coverage of the part reported over both sides; values: owner decides in this package (after M2o.5) | 20 | |
| M2o.7 | Registration for a flip: dowel holes generated on the flip's axis (count, diameter, depth), kept off the part and its tabs and checked symmetric about the axis; a `stock_bottom_center` WCS origin (additive, D27); the tool-change note names where Z zero is (after M2o.5) | 8 | |
| M2o.8 | An inlay's pocket with a start depth (D188): `inlay.of` accepts a pocket with `start_depth`, `Df`, the plug's start depth and the fit measured from the pocket's surface, the fit check also against the material above that surface; the corpus pair's goldens unchanged, a pair with a start depth as the test | 8 | |
| M2o.9 | `vcarve` from a lowered surface (D188, the later route): `heights.top` below the stock top, reading the in-process material over the regions grown by the bit's body, an error with its place where material still stands there (after M2o.4, M2o.10) | 12 | |
| M2o.10 | Oracle (oracle-only session, D33; assigned by the owner; D188): the reference derives a carving from a lowered top, on a drawing and on a 3D part (the part less the carving); values: owner decides in this package (before M2o.9) | 12 | |
| M2o.11 | An inlay on a lowered surface: `inlay.of` accepts a pocket with a `heights.top` below its stock top, the fit measured from that surface and checked against the pocket side's real material (a dish's rim, the board outside the margin) (after M2o.8, M2o.9) | 8 | |
| M2o.12 | The plug's outline as an option of the inlay: a cut-out round the margin, or the whole board cleared down to the plug's face, so no uncut board meets the pocket's side; the fit report says which | 6 | |
| M2o.13 | The glued plug in the stock: a setup's stock as an earlier setup's result plus a box, the plug's board (additive, D27), so the dish is cut through the plug on the material that is there (D188); flush trimming as a facing bounded by picked faces (after M2o.5, M2o.6) | 10 | |
| M2o.14 | Waterline levels in a floor's plane: a flat floor under a fillet plans with the default `flat_levels`; where a level is still refused, the message names `flat_levels` and `heights.bottom` | 4 | |
| M2o.15 | `zlevel` on picked faces (the dish only), as the raster's of M2m.5: the levels kept to the picked faces' footprint, the stock beside it left standing (after M2m.5) | 8 | |
| M2o.16 | `job.run` for every setup in order (CLI `run` and MCP `job_run` without `setup`): one result with each setup's files, warnings and time and the job's total, a flipped setup after the setup it names; `job.validate` runs the checks that need no planning (a V-carving's `heights.top`, a facing without a part) | 6 | |
| M2o.17 | `verify_ignore`'s `outside_part: { margin }` (D190): the entry in the format and schema (additive, D27), the engine hands the stock outside the judged part's silhouette, grown by the margin, to the oracle as ignore regions, as it hands D141's polygons; a region the oracle's ignore regions cannot say is an `oracle` issue, not an edit | 3 | |
| M2o.18 | A cut-out without tabs warns (D191): the generator's `cut_free_without_hold` warning with its location for a profile that frees a part with no tabs and no skin, from the tab rules' frame test; a code and explanation of its own, apart from the oracle's `part_not_held` (D33); none on a cut with tabs that bridge or with a skin | 3 | |
| M2o.19 | A drawing off the stock top (D192): an info naming the unused Z offset of a drawing placed at a Z other than its setup's stock top, cleared by placing the drawing; none on the corpus and example jobs once their drawings are placed, their programs unchanged | 2 | |
| M2o.20 | The CLI's `nest` takes keep-outs and flaws, as `job.nest` does | 2 | |
| M2o.21 | Corpus: the coaster, generated in code after the owner's (a disc dished on both sides with a cove up to the rim, and two designs of real curved outlines, one for a V-carved inlay in each floor): one job with both dishes, both inlay pockets and plugs, the flip, the registration and the cut-out with tabs, on no workaround stock; floors in `expect.json`; the corpus number the next free one when the package starts. The owner's own STEP and both SVGs, released by the owner under CC0 on 2026-12-30, go to `pathcraft-cam/pathcraft-corpus` (`step/owner/`, a CC0 row for each in that repository's `ATTRIBUTION.md`; D50), and a test runs the job on them from the pinned companion repository where it is available (after M2o.1 to M2o.8, M2o.12 to M2o.17) | 8 | |

Exit criteria:
- [ ] The coaster runs as drawn, as one two-sided job: `job.run` plans every setup in order with 0 blocking findings, on the corpus part and on the owner's STEP and both SVGs unchanged (M2o.21's job and its test on the owner's files, run by M2o.16).
- [ ] Both sides are verified on the stock the machine really holds: side B's programs are judged on side A's result turned over, with no stock typed for it, and the part's coverage is reported over both sides (M2o.6; M2o.21's floors).
- [ ] The two plugs fit: each plug's `inlay_fit` against its pocket carved with a start depth, with no `inlay_interference`, and each dish cut through its glued plug with 0 gouges (M2o.8, M2o.13; M2o.21).
- [ ] A cut-out that frees a part without tabs or a skin gives `cut_free_without_hold` with its location, and the same cut with tabs that bridge gives none (M2o.18's tests).

## M3 — 3D finishing and roughing (≈ 184 h)

Blocked by: —

Goal: 3D parts: STEP (PathCraft's own parser, reading and tessellation, and the
validation of the mesh, architecture §3, D52) and 3MF import, ball and bull-nose cutters,
drop-cutter raster finishing, waterline, Z-level roughing with allowance, hemisphere and
freeform corpus parts. The oracle (owner approval) gains the golden-section sweep and exact part check for ball
and bull-nose cutters, and measures finishing leftover normal to the surface (D54).

| ID | Work package | h | Done |
|---|---|---|---|
| M3.1 | Shared change: arcs through `Chain` | 6 | ✓ #64 (1 h) |
| M3.2 | Ball and bull-nose cutters | 6 | ✓ #69 (0.6 h) |
| M3.3 | Oracle for ball and bull-nose cutters (D49, D33) | 20 | ✓ #65 (2 h) |
| M3.4 | 3MF import | 10 | ✓ #66 (1 h) |
| M3.5 | STEP import with the validation wrapper | 18 | ✓ #68 (2 h) |
| M3.6 | BVH and drop-cutter core | 16 | ✓ #75 (0.7 h) |
| M3.7 | `dropcutter` raster finishing | 14 | ✓ #81 (2.5 h) |
| M3.8 | `waterline` strategy | 16 | ✓ #82 (1.6 h) |
| M3.9 | `zlevel` roughing | 16 | ✓ #76 (1.2 h) |
| M3.10 | The 3D operation kinds in job, engine, CLI, MCP and UI; slope regions (D53) | 12 | ✓ #93 (1.9 h) |
| M3.11 | Corpus: hemisphere (R25), stepped bosses, thin wall and a freeform part, generated in code as STL, with goldens, floors and injected faults; the exit-criterion tests on them (after M3.3, M3.7–M3.9, M3.14) | 10 | ✓ #188 (2.5 h) |
| M3.12 | STEP corpus: the 33 NIST CTC, FTC and STC files (AP203 and AP242) in `pathcraft-cam/pathcraft-corpus` (D50), fetched at a pinned commit and checked against its `SHA256SUMS` by `xtask`, never committed here; the import test (≥ 30/33, every failure an error) (after M3.13; 32 of the 33 NIST files import, 33 of 34 with the owner's part, the floor `MIN_IMPORTED` in `xtask/src/step_corpus.rs`) | 8 | ✓ #187 (0.9 h) |
| M3.13 | PathCraft's own STEP face tessellation (D52) | 24 | ✓ #74 (2 h) |
| M3.14 | Oracle: finishing leftover measured normal to the surface (D54, D33) | 8 | ✓ #104 (0.4 h) |

Exit criteria (met 2026-12-18: the full CI run on `main`, 50030501442, is green on every platform):
- [x] Hemisphere R25, ball R3, stepover 1.0 mm: measured scallop within the [oracle.md](oracle.md) §3 analytic band; coverage ≥ 99 % within scallop_max + tol. It is measured on a steep-and-shallow job (D53): raster finishing (M3.7) where the surface is shallower than 45° and waterline (M3.8) where it is steeper, each bounded by the slope region from the part's normals (M3.10). Coverage and scallop are measured normal to the surface (D54, M3.14). *(tests: `the_d53_job_on_the_hemisphere_r25_leaves_the_analytic_scallop_and_covers_99_percent` (crates/engine/src/corpus_3d_tests.rs))*
- [x] Drop-cutter vs oracle opening: max |CL-z − opening-z| ≤ 0.005 mm over 10⁴ random points on 5 meshes (flat, ball, bull). Test: `the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points` (`crates/engine`), against the oracle's `ExactPart::opening`. *(tests: `the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points` (crates/engine/src/dropcutter_oracle_tests.rs))*
- [x] Z-level roughing leaves allowance 0.3 ± 0.05 mm on all corpus 3D parts; 0 gouges. *(tests: `zlevel_roughing_leaves_0_3_mm_allowance_with_no_gouge::{c17_hemisphere_r25, c18_stepped_bosses, c19_thin_wall, c20_freeform, on_every_corpus_3d_part}` (crates/engine/src/corpus_3d_tests.rs))*
- [x] Waterline on hemisphere: loop radii match analytic values ±0.005 mm at 10 Z levels. *(tests: `waterline_loop_radii_on_the_hemisphere_match_the_analytic_circles_at_ten_levels` (crates/engine/src/corpus_3d_tests.rs))*
- [x] STEP import succeeds on ≥ 90 % (30 of 33) of the corpus STEP files: the NIST CTC, FTC and STC files, AP203 and AP242, exported by several CAD programs (D50); every failure is an error, never a wrong part. *(`cargo xtask step-corpus` (xtask/src/step_corpus.rs, floor `MIN_IMPORTED` = 33), CI job `gates (ubuntu-24.04)`: 33 of 34 files import, the one failure an `import_failed` error; tests: `only_import_errors_are_allowed_failures` (xtask/src/step_corpus.rs))*
- [x] A STEP file with a face or an edge that PathCraft does not read produces an import error, not a part (regression test). *(tests: `a_face_that_is_not_read_is_an_error`, `an_edge_that_is_not_read_is_an_error` (crates/import/tests/step.rs))*

## M4 — Adaptive clearing and rest machining (≈ 154 h)

Blocked by: —

Goal: engagement-controlled clearing, **Stage A** only: offset pocketing with engagement
limiting (corner loops, local trochoids, feed modulation), implemented solely from Choy & Chan
2003, Bae et al. 2003, Pateloup et al. 2004 and Ibaraki et al. 2010, each named in the module's
`//! Source:` note. **Stage B** (true constant-engagement clearing) is not built until the owner
has commissioned a patent freedom-to-operate review: commercial constant-engagement methods are
patented (for example US 8,295,972, priority 2008), and neither licence protects users
(Apache-2.0's patent grant covers only contributors' own patents, MIT has none) (D21). 2.5D
first, then on Z-level layers; 2D and 3D rest machining from the simulated stock; a cycle-time
estimator with acceleration limits.

| ID | Work package | h | Done |
|---|---|---|---|
| M4.1 | Oracle: the radial engagement of every cutting move against the simulated stock, its maximum per operation and where it occurs in the report (D33: the oracle-only session the owner assigns; lands before M4.4, M4.5 and M4.7) | 16 | |
| M4.2 | Shared change: a setup's in-process material for the generators: the 2D regions left at a height after the earlier operations, and a heightfield of the stock after them for a 3D part; in the strategy crate, sharing no code with the oracle | 14 | |
| M4.3 | Engagement geometry: the radial engagement angle of a round tool moving along a path through a material region, sampled along the path (Choy & Chan 2003; Bae et al. 2003) | 10 | |
| M4.4 | `adaptive` 2.5D: offset paths smoothed (Pateloup et al. 2004), with corner loops where the engagement would pass the target (Choy & Chan 2003) (after M4.1–M4.3) | 16 | |
| M4.5 | Local trochoids where a pass would cut at full width (slots, necks, the first pass) (Ibaraki et al. 2010) (after M4.4) | 14 | |
| M4.6 | Feed modulation: a feed per move from its engagement at equal maximum chip load, within the machine's limits (Bae et al. 2003); the feed scale per move in the strategy output (shared change) (after M4.3) | 10 | |
| M4.7 | `adaptive` on Z-level layers: each level's material (`zlevel`) as the region to clear (after M4.4) | 10 | |
| M4.8 | 2D rest machining: the material an earlier tool left (M4.2, `rest`) cleared with a smaller tool, as pocket or adaptive passes (after M4.2) | 12 | |
| M4.9 | 3D rest machining from the simulated stock: Z-level and drop-cutter passes limited to where the heightfield (M4.2) stands above the part plus allowance | 16 | |
| M4.10 | Cycle-time estimator: the posted program's moves with per-axis acceleration limits and junction speeds (trapezoidal velocity profiles from a textbook source, never a firmware's planner), beside the verify report (the report itself is the oracle's) in CLI, MCP and UI | 12 | |
| M4.11 | The `adaptive` kind in job, engine, CLI and MCP, and it, the rest options and feed modulation in the UI (after M4.4, M4.8) | 10 | |
| M4.12 | Corpus: engagement pockets (open pocket, slot, sharp corners, island) and a rest part (6 mm rough, 2 mm rest), with goldens, floors and injected faults; the exit-criterion tests, adaptive against offset cycle time (after M4.4–M4.11) | 10 | |
| M4.13 | Cycle-time check against the times measured on two machines (the owner's logs) (after M4.10) | 4 | |

Exit criteria:
- [ ] Oracle-measured radial engagement never exceeds target + 5° on corpus pockets (the engagement metric is added to the oracle with owner approval). The rule (D71): an operation's largest engagement over level and rising moves above its target + 5° is the `warn` finding `engagement_over_target`; descending moves (ramps, helices) are reported apart and not compared; entries count, so a generator that promises an engagement enters so that no level move slots, the level turn after a helix included.
- [ ] Adaptive vs offset pocketing on corpus: estimated cycle time ≤ 0.9× at equal max chip load, 0 gouges.
- [ ] Rest machining after a 6 mm rough with a 2 mm tool: coverage ≥ 99.5 % and removed volume = the analytic remaining volume ±2 %.
- [ ] Cycle-time estimate within ±10 % of the times measured on two real machines (owner-provided logs).

## M5 — v1.0 release (≈ 370 h)

Blocked by: — (packages: M5.26's FluidNC column for the owner's acceptance run on the ESP32
(D88); M5.29's macOS package for the owner's licence review of the
objc2 crates and `dispatch`; the Smoothieware and Makera columns of M5.21 and M5.26 for M1.18
and M1.20)

Goal: the committed v1 controllers (GRBL 1.1, Smoothieware with its Makera branch, LinuxCNC) with
goldens, plus FluidNC,
the conditional controller the owner chose for v1.0 (D88); a machine library (≥ 8 desktop
machines); single-line engraving (font from the `PATHCRAFT_FONTS_DIR` build input); a PCB stock
workflow (isolation and engraving from SVG or DXF; Gerber later, see "Later"); a docs site; installers for
Windows, macOS and Linux (release packaging, below); MCP tool docs and an agent tutorial. The oracle
(owner approval) gains the V-bit, chamfer and engraver sweep ([oracle.md](oracle.md) §3), and the
tri-dexel stock for +Z tools, so the thread mill is verified on it (D90). Added by
the owner (2026-11-02):

* **V-carving** (≈ 24 h, after M4's rest machining): V-bit walls from the region's medial axis
  (depth from the bit angle and local width, limited by the bit's depth), and a **flat-bottom
  mode** where an end mill clears the bottom and the V-bit cuts the walls down to it. Places
  neither tool reaches at full depth get a corner cleanup (the V-bit at the depth it fits, else
  a smaller tool through rest machining); what remains is an unreachable warning with its
  location. Sources: [Scorchworks, "F-Engrave calculations"](https://www.scorchworks.com/Fengrave/f-engrave_calculations.htm)
  (F-Engrave is GPL; its code is never read) and the medial-axis literature. One editor preset
  sets it up.
* **Nesting** (≈ 24 h): part outlines (a drawing's regions; a mesh or STEP part's silhouette on
  XY) packed onto the stock with [sparrow](https://github.com/JeroenGar/sparrow) (MIT) on
  [jagua-rs](https://github.com/JeroenGar/jagua-rs) (MPL-2.0, unmodified; AGENTS.md rule 5):
  separation from the tool diameter plus a gap, allowed rotations per part, clamps, keep-outs
  and stock flaws as holes. Parts inside other parts' holes are not supported (jagua-rs 2.0).
  Sparrow's search is random and timed, so nesting is a command that stores each instance's
  placement in the job (additive, D27); G-code comes from the stored placements and stays
  deterministic (architecture §10). Native and browser builds; one sheet per run.
* **Laser engraving, flat** (≈ 30 h): a laser tool kind (spot size, power range), a GRBL
  laser-mode dialect (`$32=1`, M4 dynamic power, S as power), engraving and cutting of 2D
  drawings at a fixed focus height. Oracle (owner approval, owner paths): the beam off on every
  rapid and at the end, power within the machine's range, no plunge semantics; a laser corpus
  part.
* **Engraving projected onto a surface** (≈ 12 h, after the flat laser): a drawing projected
  along Z onto a mesh or STEP part, for a cutter (drop-cutter along the path, at the engraving
  depth) and for the laser (focus height following the surface).
* **V-carve inlays** (≈ 33 h; added by the owner, 2026-12-06, D79): a pocket (female) and a
  plug (male) cut from the mirrored design and glued together. One job holds two setups, the
  pocket board and the plug board, with the same drawing placed mirrored in the plug's. The
  pocket is an ordinary flat-bottom `vcarve`. The plug is a `vcarve` linked to it by an additive
  `inlay: { of, glue_gap, depth, margin }`: at planning time it takes the pocket operation's
  regions (mirrored, and inverted within `margin`), its V-bit and its floor depth `Df`, and cuts
  with the start depth `S = Df − glue_gap`, so its walls meet the drawn outline at `S` below its
  top. Only the plug's own values are stored on it; an edit of the pocket moves the plug at the
  next plan. Rejected (D79): one operation across both setups (an operation belongs to one setup,
  stock, WCS and program) and a template expanded into plain operations (the first edit breaks
  the link). The clearing pockets derive their wall allowance from the V-carve they serve. A fit
  check compares the two carvings depth by depth, reports the smallest gap and refuses
  interference. The oracle's reference derives the V-carved shape first (D33: oracle packages
  land before the generators they judge).

* **Thread milling** (≈ 34 h; added by the owner, 2026-12-07): internal and external threads
  cut by a single- or multi-form thread mill on a helix of one pitch per turn, entered and left
  on arcs, in radial passes. The thread's profile is the ISO 68-1 basic profile computed from
  the major diameter and pitch (no thread tables). A thread mill's tooth sits on a narrower neck,
  so the oracle sweeps a profile whose radius is not monotonic in height and checks the neck
  against the wall; that oracle package lands first (D33).

* **Release packaging** (≈ 26 h; added by the owner, 2026-11-03). The two executables
  (`pathcraft`, and `pathcraft-cli`, also the MCP server) find the machine library and the
  examples only in the directory they start from (`./machines`, `./corpus`).
  1. **Start anywhere** (≈ 8 h; it depends on no other package): the built-in
     machine library and the examples compiled into the binaries, the user's own machines and
     tools in the configuration directory, `--machines` and the `PATHCRAFT_*` variables kept for
     development; on Windows the C runtime linked statically (`+crt-static`) or shipped, checked
     on a clean Windows. A portable zip works from here on.
  2. **Installers** (≈ 12 h) with `cargo-packager` (a build tool, not shipped; its licence read
     before use): Windows, a per-user NSIS setup (no administrator rights) with Start menu and
     uninstall entries and `pathcraft-cli` on the PATH as an option, plus a portable zip; Linux,
     an AppImage and a `.deb` with `.desktop` file, icon and file type; macOS, an `.app` in a
     `.dmg` for Intel and Apple Silicon. The icon in every size, from the one drawn in code.
     Every package carries the licence texts (`ATTRIBUTION.md`, the egui font licences, the
     MPL-2.0 note naming where jagua-rs's source is).
  3. **Release workflow** (≈ 6 h), on version tags only: every platform built, the packages and
     their SHA-256 checksums attached to a GitHub release, the reproducible build checked. A new
     installer installs over the old version; an update check, winget, Homebrew and Flathub may
     follow in v1.x.

  **Unsigned** (owner, 2026-11-03): v1.0 ships without code signing. Integrity comes from the
  published checksums and the reproducible build; the docs show the first start per platform
  (Windows: "More info" → "Run anyway"; macOS: allowing the app once under Privacy & Security,
  or building from source). Signing waits until users ask for it or a sponsor pays ("Open").

FluidNC is v1.0's conditional controller (D88): it runs only on the ESP32, so the owner's ESP32
runs the same firmware as a user's machine. grblHAL (close to GRBL 1.1) and Mach3/4 (Windows and
a licence) follow in v1.x ("Later").

| ID | Work package | h | Done |
|---|---|---|---|
| M5.1 | Shared change: the cutter kinds `vbit` (included angle, tip diameter), `chamfer` (angle, tip and body diameter) and `engraver` (angle, tip flat) in `pathcraft-tool` with their profile function and validation, in the tool schema and the tool library; every existing operation refuses them with `unsupported` at its `tool` | 6 | |
| M5.2 | Oracle: the sweep of V-bit, chamfer mill and engraver, the 0.01 mm cells on tiles over the engraving region ([oracle.md](oracle.md) §3), analytic V-groove tests and injected faults (D33: the oracle-only session the owner assigns; after M5.1; lands before M5.3–M5.5, M5.7–M5.9 and M5.14) | 12 | |
| M5.3 | `engrave`: a drawing's open and closed curves followed on centre at a depth with an engraver, V-bit or end mill, the cut width at that depth in the diagnostics; the kind in job, engine, CLI, MCP and UI, and the tool editor's fields for the three cutter kinds (after M5.2) | 8 | |
| M5.4 | Engraving text (D78, architecture §3 "Engraved text"): single-line fonts read from `PATHCRAFT_FONTS_DIR` by file stem, SVG 1.1 fonts and Hershey `.jhf` by extension (a missing font is `font_missing`, rule 8), an additive `text` selection in an engrave operation's geometry laid out into curves (content, font, size, spacing, alignment, position; D27) that `engrave` follows; the engraved-text corpus part, its font data generated in code for the test (after M5.3) | 8 | |
| M5.5 | `chamfer`: a chamfer mill or V-bit along selected contours at a chamfer width, the tip kept below the edge by an offset, places the tool's body does not fit an `unreachable` warning; the kind in job, engine, CLI, MCP and UI; the chamfered-block corpus part (after M5.2) | 6 | |
| M5.6 | Shared change: the medial axis of a region with holes and arcs in `geom` (segments with the local clearance radius along them), bounded and checked by property tests against the distance to the boundary | 8 | |
| M5.7 | `vcarve`: V-bit walls from the medial axis, the depth from the bit angle and the local width, limited by the bit's cutting depth and the operation's maximum depth; the kind in job, engine, CLI and MCP (after M5.2, M5.6) | 8 | |
| M5.8 | V-carving's flat-bottom mode (an end mill clears the bottom, the V-bit cuts the walls down to it), the corner cleanup (the V-bit at the depth it fits, else a smaller tool through M4.8's rest machining), `unreachable` warnings with locations for the rest, the editor preset and the UI; corpus text and a sharp-cornered drawing, with and without flat bottom (after M5.7, M4.8) | 8 | |
| M5.9 | PCB workflow: a PCB stock preset (board size, copper thickness), isolation passes around the copper regions of an SVG or DXF at the cutter's width at depth, with the number of passes and their overlap, traces closer than that width an `unreachable` warning; outline and engraving through `profile` and `engrave`; the PCB isolation corpus board (after M5.3) | 8 | |
| M5.10 | Shared change: the laser in the formats (additive, D27): a laser tool kind (spot size, power range), a machine's laser (power range, the S value of full power), and beam power on a move in the strategy output and the IR; a spindle operation given a laser, and a laser operation given a cutter, are `unsupported` | 6 | |
| M5.11 | Oracle: laser programs: the reader's laser mode (M4 dynamic power, S as power), the beam off on every rapid and at the end, power within the machine's range, no plunge semantics at a focus height that may follow a surface, the burnt track against the drawing; injected faults (D33: the oracle-only session the owner assigns; after M5.10; lands before M5.12, M5.13 and M5.15) | 10 | |
| M5.12 | GRBL laser-mode dialect: M4 with S as power, S0 on every move that must not burn, the header comment naming the `$32=1` the machine needs, no spindle, coolant or tool-change words; goldens (after M5.10, M5.11) | 5 | |
| M5.13 | Laser engraving and cutting of 2D drawings at a fixed focus height: curves followed at a power and feed, closed regions filled by raster lines with overscan, cutting in passes; the kinds in job, engine, CLI, MCP and UI; the laser corpus part (after M5.11, M5.12) | 9 | |
| M5.14 | Engraving projected onto a surface, cutter: a drawing's curves projected along Z onto a mesh or STEP part, the tool dropped onto the surface along the path (the mesh's drop-cutter) and lowered by the engraving depth, curves that leave the part or meet walls steeper than the tool cuts as warnings with locations (after M5.3) | 7 | |
| M5.15 | Engraving projected onto a surface, laser: the focus height following the surface under the projected curves, within the machine's Z feed and a focus tolerance (after M5.13, M5.14) | 5 | |
| M5.16 | Nesting's dependencies: sparrow (MIT) and jagua-rs (MPL-2.0, unmodified from crates.io): each licence file read and recorded in `ATTRIBUTION.md`, jagua-rs and what comes with it marked there as MPL-2.0 with the place of its source, the audit for `std` transcendentals, `getrandom`, threads and time (architecture §10, §11), a build for `wasm32-unknown-unknown`, behind a `nest` feature. The crates.io crate named `sparrow` is another program, so sparrow comes from its git repository at a pinned revision, which needs the owner's entry in `deny.toml` | 3 | |
| M5.17 | Shared change: nesting in the job format (additive, D27): instances of a part with a stored placement each, and the nesting parameters (gap, allowed rotations per part, keep-outs and stock flaws); every instance machined by the part's operations, validation of placements against the stock | 4 | |
| M5.18 | Part outlines for nesting: a drawing's regions, and a mesh or STEP part's silhouette on XY as regions with holes, grown by half the separation; a part lying in another part's hole is `unsupported` | 5 | |
| M5.19 | `job.nest`: the outlines packed onto one sheet with sparrow (separation from the tool diameter plus the gap, rotations, clamps, keep-outs and flaws as holes), its random search seeded from the job and bounded by a count budget (owner, 2026-11-23; architecture §11), the placements stored by one `job.edit`; parts that do not fit are an error naming them; native and wasm; CLI and MCP (after M5.16–M5.18) | 8 | |
| M5.20 | Nesting in the UI (a *Nest* action with its parameters and the instances in the 3D view) and the mixed corpus sheet of DXF, SVG and mesh parts: no gouge in a neighbouring part, every gap at least the separation, the stored job's G-code byte-identical on every platform (after M5.19) | 4 | |
| M5.21 | The corpus on every v1 dialect: `verify-corpus` and the goldens run every corpus part and applicable operation on each v1 dialect (GRBL 1.1, LinuxCNC, Smoothieware once M1.18 is in, Makera once M1.20 is in, and each conditional dialect that lands), with a floor per dialect | 6 | |
| M5.22 | Oracle: the reader profile of FluidNC (D88): arc tolerance, comment forms, the I/J mode and M6 as its documentation gives them (owner paths, D33: the oracle-only session the owner assigns; lands before M5.25) | 3 | |
| M5.25 | FluidNC dialect with goldens, from its documentation, its facts in the research notes verified first (after M5.22; accepted on the owner's ESP32 without a machine, M5.26, D88) | 4 | |
| M5.26 | Controller acceptance: for each v1 dialect a set of at least 3 corpus parts posted and verified, with the checklist the owner runs on the controller or its official simulator (preamble accepted, arcs, line length, tool change); FluidNC's on its firmware on the owner's ESP32 without a machine, each program run to its end with no alarm or error and the reported positions checked against the program's end points (D88) and the results recorded in gcode.md; Makera's on the owner's Makera Z1 Pro; the stock `smoothieware` dialect has no acceptance run and stays marked as not accepted on hardware (D100); GRBL 1.1's arc radius tolerance and line limit found in a source or measured there (after M5.21) | 4 | |
| M5.27 | Machine library: at least 8 desktop machine definitions as original data (generic machines by controller, size and spindle or laser, for every v1 dialect), each with its `ATTRIBUTION.md` row, validated and run on a corpus job by a test; machines named after products only as the owner decides (the Makera Z1 and Z1 Pro: D100, M1.20) | 6 | |
| M5.28 | Start anywhere: the built-in machine library and the examples compiled into both binaries, the user's machines and tools in the configuration directory, `--machines` and the `PATHCRAFT_*` variables kept; the Windows C runtime linked statically or shipped; a portable zip | 8 | |
| M5.29 | Installers with `cargo-packager` (its licence read first): Windows per-user NSIS setup and portable zip, Linux AppImage and `.deb`, macOS `.app` in a `.dmg` for both architectures; the icon in every size from the one drawn in code; the licence texts in every package (`ATTRIBUTION.md`, egui's font licences, the MPL-2.0 note for jagua-rs) (after M5.27, M5.28; the MPL-2.0 note after M5.16) | 12 | |
| M5.30 | Release workflow on version tags: every platform built, packages and SHA-256 checksums attached to a GitHub release, the build repeated on a second builder and the hashes compared, a new installer installing over the old version (after M5.29) | 6 | |
| M5.31 | Fuzzing: `cargo fuzz` targets for the G-code parser and every importer (STL, DXF, SVG, 3MF, STEP), a seed corpus checked in, the 24 h run; each panic found fixed with its regression test, one in the oracle's paths filed as an `oracle` issue | 6 | |
| M5.32 | Release audit: `cargo deny` clean on every release target, `ATTRIBUTION.md` checked against `cargo metadata` by a gate, the STEP parser `ruststep` evaluated again (D51: its unmaintained `proc-macro-error` and its panics on oversized numbers; an upstream release or PathCraft's own ISO 10303-21 reader), the result put to the owner | 4 | |
| M5.33 | Docs site: a static site built in CI from the repository (the generator a build tool, its licence read first): the command reference generated from `schemas/commands.json`, the format references from `schemas/`, the machine library and the dialect notes; a gate checks its links and that every command and machine has its page | 6 | |
| M5.34 | User guide on the site: installing and the first start per platform (unsigned builds), from a part to a verified program in the app and the CLI, a page per workflow (2.5D, 3D, V-carving, engraving and text, PCB, nesting, laser), choosing a machine and controller; its command lines run as tests (after M5.33 and the operations it describes) | 8 | |
| M5.35 | MCP tool docs and the agent tutorial: every tool's description, parameters and examples complete (a test refuses a command without a summary, a body and an example), and a tutorial that takes an agent from a part to verified G-code over `pathcraft-cli mcp`, its calls replayed as a test against the stdio server (after M5.33) | 6 | |
| M5.36 | Own ISO 10303-21 reader for STEP import (owner, 2026-11-23, D51): the exchange structure parsed by PathCraft's own bounded reader under the existing entity mapping, ruststep and its dependencies removed, the `catch_unwind` boundary and the RUSTSEC ignore dropped, STEP built for wasm | 10 | |
| M5.37 | Oracle (oracle-only session, D33; assigned by the owner, D79): `pathcraft-reference` derives the shape a `vcarve` leaves (walls at the bit's angle from the regions' outlines, the depth limits, flat bottom and start depth), so a V-carving setup from a drawing runs without a `verify_part`; injected faults (a wall cut past the outline, a floor too deep) caught at their line; the tolerance values the owner's | 10 | |
| M5.38 | `vcarve` start depth: the walls meet the outline `start_depth` below the stock top and the cone cuts above it, the depth limits and flat-bottom mode measured from it; `heights.top` stays the stock top (after M5.8; merges after M5.37) | 6 | |
| M5.39 | Inlays in the job and engine (D79): the plug's `inlay` link (additive, D27), its derived regions, V-bit and start depth, the clearing pockets' derived allowance, validation (another bit, `glue_gap` above `Df`, a plug floor too close to `S`), the fit check; CLI and MCP (after M5.38) | 8 | |
| M5.40 | Inlays in the app: an *Inlay* action on a V-carving that adds the plug setup, the mirrored placement, the plug and its pockets; the plug's inspector shows the shared values read-only, set on the pocket (after M5.39) | 6 | |
| M5.41 | Inlay corpus pair: a design with sharp corners and an island letter, pocket and plug in one job, both verified, and a fit test (after M5.39) | 3 | |
| M5.42 | Oracle (oracle-only session, D33; assigned by the owner; after M5.47): the thread mill's sweep into the tri-dexel stock (D90), a form tooth (single-form, or a row of teeth for multi-form) on a neck narrower than the tooth, so the profile's radius is not monotonic in height; the neck's and holder's collisions with the wall above the cut; helical G2/G3 moves with a pitch per turn swept exactly; injected faults (a flank gouge, a tooth below the thread's depth, a neck touching the wall) caught at their line; the tolerance values the owner's | 10 | |
| M5.43 | Thread-mill cutter kind (additive, D27): the tooth's form angle, its flat or radius at the crest, the tooth count and pitch for multi-form tools, the neck diameter and length; `Cutter::profile` and validation (a neck wider than the tooth is an error) | 3 | |
| M5.44 | Thread milling (`thread` op, additive, D27): internal and external threads from the major diameter, pitch, hand, length and the ISO 68-1 basic profile (formulas, no thread tables); one helix turn per pitch in G17 with arc lead-in and lead-out, radial passes, climb or conventional, a multi-form tool's shorter climb; a hole too small for the tool, a pitch the tool's teeth don't match or a tool axis other than +Z is an error; engine command, CLI and MCP (after M5.43; merges after M5.42 and M5.50) | 14 | |
| M5.45 | Thread milling in the app: the operation's inspector, the hole or boss it picks from a drawing's circles or a part's cylindrical faces, the thread's preview (after M5.44; the faces after M5.54 and M2h.11) | 4 | |
| M5.46 | Thread corpus part: a block with internal threads (metric coarse and fine, right- and left-hand, one blind) and a stud with an external thread, verified, the thread's flanks checked against the reference profile (after M5.44) | 3 | |
| M5.47 | Oracle (oracle-only session, D33; assigned by the owner; before M5.42, D90): the `TriDexel` stock model behind `StockModel` for box stock and the +Z tool axis, the sweep of every cutter the heightmap sweeps, the order-dependent checks on it (rapid contact, shank, ramp, spindle off); it agrees with the heightmap within the owner's bounds on every M0–M3 corpus case; its sources read and named (values (cell size, caps, the bounds of agreement with the heightmap): owner decides in this package; D91) | 18 | |
| M5.48 | Oracle (oracle-only session, D33; assigned by the owner; after M5.42, D92): snapshots and playback of the tri-dexel stock for +Z tools (`stock_snapshots`, `StockPlayer`), bit for bit the stock of a full run | 6 | |
| M5.49 | Simulation of the tri-dexel stock (D92): `sim.stock`, `sim.advance` and `sim.render_png` draw it as a mesh for a setup the oracle judged on it, so a milled thread shows in Simulate; a test compares the drawn stock with the oracle's (after M5.48, M5.44) | 6 | |
| M5.50 | Oracle (oracle-only session, D33; oracle.md §2c item 4, there M5.42b): `pathcraft-reference` derives each thread a `thread` operation cuts from the job alone (the selected full circles, the +Z axis, the ISO 68-1 profile, the Z range from the tool's lowest tooth and `heights`, the phase of the job's contract), which the engine hands `verify_threads` in place of the generator's own targets (after M5.44's job change) | 4 | ✓ #476 |
| M5.51 | Oracle (oracle-only session, D33; oracle.md §2c items 4 and 5, there M5.42b): the exact check of a thread mill's moves against the analytic thread and the mesh (the coaxial helix by screw invariance, every other move by a certified Lipschitz search, the inside corners' branch-and-bound), its gouges reported beside the thread region's at `tol.gouge` (D91), a bounded budget per move; a defect thinner than a cell in two directions is caught, and every gouge the region reports the exact check reports too (after M5.50) | 12 | |
| M5.52 | Oracle (oracle-only session, D33; oracle.md §2c item 5, there M5.42b): the surface a tooth's section can reach in the thread's root, so the corners a crest narrower than the ISO root leaves are not reported as leftover, and leftover beyond that surface still is (after M5.50) | 4 | |
| M5.53 | Shared change: a `thread` on a 3D part (additive, D27, D114): its target the coaxial cylindrical faces a face selection names (M2h.11), a hole or a boss with its diameter, axis and Z range; validation refuses faces that are not one coaxial cylinder, and an axis other than +Z is `unsupported_axis_mode` (rule 7) (after M5.44) | 4 | |
| M5.54 | Thread milling on a 3D part's cylindrical faces: the strategy reads the M5.53 target as it reads a drawing's circle, the stock and part from the mesh or STEP part; a corpus job on a mesh part with one internal and one external thread, verified (after M5.53; merges after M5.55) | 4 | |
| M5.55 | Oracle (oracle-only session, D33; assigned by the owner; D114): `pathcraft-reference` derives the thread of a `thread` on a 3D part's faces from the job alone (the faces' cylinder, its axis, which must be +Z, and Z range, the contract's profile and phase), and judges it as a drawing's thread; a stud or hole whose faces miss the thread is caught (after M5.53) | 6 | |
| M5.56 | Oracle (oracle-only session, D33; assigned by the owner; D116): the reference ends a thread's crest at the drawn diameter (min(D, drawn) around a boss, max(D₁, drawn) in a hole, architecture §3's contract), so a blank made to its tolerance class is no gouge, and a cut past the drawn crest still is (after M5.50) | 3 | |
| M5.57 | The thread strategy's reading of the contract (`strategy::thread::targets`) ends the crest at the drawn diameter as M5.56 does, the engine test holding it equal to the reference on a stud drawn below D and a hole drawn above D₁ (after M5.56) | 2 | |
| M5.58 | Oracle (oracle-only session, D33; assigned by the owner; D116 (c)): the reference lets a thread's root lie deeper than the ISO 68-1 basic profile, down to a stated limit: a nut's crest past D (D has no upper limit in ISO 965-1), a bolt's below d₃ only within its tolerance class's root rule; a cut past the limit is still a gouge (values: proposed from ISO 965-1, the owner decides them in this package) | 4 | |
| M5.59 | The thread strategy accepts a thread mill whose crest is narrower than the mating root's flat where the root it cuts stays within M5.58's limit, and refuses it at `/tool` with the depth past the limit otherwise; the engine test holds the strategy's reading equal to the reference's; a corpus or engine job with a partial-profile mill, verified (after M5.58) | 3 | |

Exit criteria:
- [ ] Every corpus part × every applicable op × every v1 dialect: 0 errors (`cargo xtask verify-corpus`, M5.21); the floors in `corpus/` are all at or above M4 values.
- [ ] Each v1 dialect's output is accepted by the real controller or its official simulator, *in the owner's lab* (owner signs off; ≥ 3 test parts cut per dialect family; M5.26's checklist, the results in gcode.md). FluidNC (D88) is accepted on its firmware on the owner's ESP32 without a machine, as M5.26 describes, and counts as a v1 dialect with the owner's sign-off in M5.26's pull request.
- [ ] V-bit, chamfer mill and engraver in the oracle (added with owner approval, M5.2): a V-groove's simulated depth and width match the closed form within the bound the owner sets; injected faults (a V-bit cutting below the part by more than `tol.gouge`, an engraver's rapid into the stock) are each caught at their line.
- [ ] Engraving: the engraved-text, chamfered-block and PCB isolation corpus parts pass the oracle with 0 gouges; a text whose font is missing from `PATHCRAFT_FONTS_DIR` is an error naming the font; on the PCB board every pair of nets is separated and every trace narrower than the cutter is a warning with its location.
- [ ] Projected engraving on a corpus dome: the groove's depth below the surface within `tol.gouge` of the set depth along the whole path, for the cutter; the laser's focus height within its tolerance of the surface.
- [ ] Machine library: at least 8 machines, each valid against the machine schema, with its `ATTRIBUTION.md` row (`cargo xtask assets`), and a corpus job runs to a verified program on each.
- [ ] Docs: the site builds in CI with no broken link and a page for every command and machine; every command line of the user guide and every call of the agent tutorial runs as a test; every registry command has a summary, a body and an example.
- [ ] Fuzzing: 24 h `cargo fuzz` on the gcode parser and importers with no panics (corpus checked in).
- [ ] Clean `cargo deny`, complete ATTRIBUTION.md, reproducible release builds (two builders, same hash).
- [ ] Release packaging: a test starts the app and the CLI in an empty directory with no `PATHCRAFT_*` variables, and both find the built-in machine library and examples; on a clean Windows, Linux and macOS machine the package installs, starts from the menu, runs the corpus pocket job to a verified program, and uninstalls without leftovers outside the configuration directory; every release asset has its published checksum.
- [ ] V-carving on corpus text and a drawing with sharp inside corners, with and without flat bottom: 0 gouges; wall depth within `tol.gouge` of the analytic V depth; every place neither tool reaches is a warning with its location (a test removes the corner cleanup and checks the warnings appear).
- [ ] Inlays: the corpus pair's pocket and plug both pass the oracle with 0 gouges against the derived V-carved shapes; the plug's walls match the pocket's, depth by depth, within `tol.gouge` once mirrored and lowered by `S`, with no interference; a plug whose pocket changes depth or bit plans again without an edit of its own.
- [ ] Nesting a corpus sheet of mixed DXF, SVG and mesh parts: the oracle finds 0 gouges in any neighbouring part, every gap is at least the set separation, and the same stored job gives byte-identical G-code on every platform.
- [ ] Laser: injected faults (beam on during a rapid, power above the machine's range, a program ending with the beam on) are each caught at their line; the laser corpus part passes the oracle.
- [ ] Tri-dexel and heightmap results agree within the [oracle.md](oracle.md) §3 bounds on every M0–M3 corpus case (the 3-axis corpus serves as known answers) (M5.47's test over the corpus).

## M6 — Indexed 4th axis, 3+1 (≈ 195 h, ±100 %)

Blocked by: —

Goal: rotary workholding (chuck, tailstock as workpiece-frame fixtures), removable rotary units
(D44: `removable` and `body` on the machine's rotary axis, `rotary_mounted` on the setup, the
mounted unit a keep-out in 3-axis setups), cylindrical clearance, the `Indexed` tool-axis policy
(the 2.5D and 3D strategies run in the rotated workpiece frame), `kin::ik` for one part-side
rotary joint, rotary post output for the v1 dialects that drive a 4th axis, the tri-dexel stock
for cylinder stock and any fixed axis and holder/shank collision in the oracle (owner approval),
rotary corpus parts. It builds on the multi-axis research of M6.1
(`local/research/controller-dialects.md`).

The design is [architecture §12.1](architecture.md#121-the-4th-axis-m6-m7). A package that
builds on text marked proposed there waits for the owner's answer (AGENTS.md, "Picking work").
M6.6–M6.10, M6.20 and M6.21 are the oracle's (D33): the owner assigns them to an oracle-only session, and each
lands before the generator packages it judges. The corpus parts are generated in code and
numbered when they are added.

| ID | Work package | h | Done |
|---|---|---|---|
| M6.1 | Research, no code: from controller documentation only, the rotary facts of LinuxCNC, Smoothieware and grblHAL (axis words, units, wrap and rollover, how a rapid moves a rotary axis, feed units of moves with rotary motion, `G93`, rotary soft limits) into `controller-dialects.md` with source keys and tags; the sources for one-rotary inverse kinematics and the swept volume of a turned cutter, each read and marked verified; what the design relies on into gcode.md | 8 | |
| M6.2 | Owner hardware check: Smoothieware's rotary behaviour on the owner's machine with its A axis (axis word, wrap and rollover, feed units for rotary moves, how `G0` moves A), from a test program M6.1 writes down; recorded in gcode.md and `controller-dialects.md` (waits on the owner; after M6.1, before M6.15) | 2 | |
| M6.3 | Shared change (`job`): D44's `removable` and `body` on a rotary axis and `rotary_mounted` on a setup; optional `clearance_r` and `safe_r` with their defaults; validation of rotary setups (the joint exists, is part-side and mounted; cylinder clearance with rotary workholding, plane with table; stock and workpiece-frame fixtures inside `safe_r`; the origin on the axis); `Machine::chain` for a rotary setup; schemas regenerated (additive, D27); generation stays `unsupported_axis_mode` in this package (M6.11, M6.12) | 10 | |
| M6.4 | Shared change (`kin`): `ik` for one part-side rotary joint in closed form (`Unreachable`, the range, hints, least travel, the fixed tie-breaks, the singular case), `part_motion` for the operation frame, `unwrap` under hints; `fk`∘`ik` round trips over a grid of poses and the hand-computed 4-axis poses | 10 | |
| M6.5 | Shared change (`geom`, `ir`): the clearance surface as a type (plane, cylinder) with its tangent height for a tool axis; `ir::validate` accepts `Indexed` blocks and `Reorient` (the axis constant between reorientations, arcs normal to it, hints for known joints only) and still refuses `Simultaneous`; a program moved between frames | 8 | |
| M6.6 | Oracle: its own forward kinematics for one rotary joint and rotary moves subdivided in joint space (oracle.md §2 step 1b); the rotary range in `envelope`; cylinder clearance and the rapid rule on it (a rotary or crossing rapid with any point of the tool inside the cylinder blocks at its line); injected faults for each (D33; before M6.11–M6.14) | 14 | |
| M6.7 | Oracle: M5.47's `TriDexel` stock extended to cylinder stock and the sweep of flat, ball and bull-nose cutters along any fixed tool axis, the order-dependent checks on them; it still agrees with the heightmap on every M0–M3 corpus case (D33; after M6.6; values for cylinder stock and a tilted axis: owner decides in this package) | 8 | |
| M6.8 | Oracle: judging on the tri-dexel stock: the exact part and fixture checks at any pose (workpiece-frame fixtures turn with the part, machine-frame ones and a unit's `body` do not), target, leftover and coverage per face of an indexed part, the report (D33; after M6.7; values (comparison tolerances): owner decides in this package) | 14 | |
| M6.9 | Oracle: shank and holder collision: the tool's holder stack as a solid of revolution above the stickout against stock, part and fixtures at every pose, with injected faults (D33; after M6.7; values (severity of a holder or shank finding): owner decides in this package) | 12 | ✓ #605 |
| M6.10 | Oracle: M5.48's snapshots and playback of the tri-dexel stock for cylinder stock and any fixed axis, bit for bit the stock of a full run (D33; after M6.7, before M6.17) | 3 | |
| M6.11 | Indexed operations in the strategies: a `Context` resolved in the operation frame (part mesh, fixtures, the stock's bounding box there, heights and `safe_z` from the clearance cylinder); every operation kind accepts `indexed` on a one-rotary machine and plans as for +Z; a 2D operation reads its drawing in the operation frame; the in-process material (`strategy::material`) of a cylinder stock, its round section where the material is read; everything else stays `unsupported_axis_mode` (after M6.3–M6.5) | 12 | |
| M6.12 | Linking for rotary setups: links at the tangent height of the clearance cylinder, fixtures of both frames and the unit's `body` avoided, a `Reorient` on the clearance surface between index positions, operations ordered by position as the job lists them, the IR written in the workpiece frame as `Indexed` blocks; the D44 keep-out in a table setup with the unit mounted (after M6.5, M6.11) | 12 | |
| M6.13 | Post: rotary output for LinuxCNC: the dialect's `rotary` entry as M6.1 verified it, `Indexed` blocks and `Reorient` as a rapid with the rotary word alone, every rotary joint commanded in a file's first rapid on the clearance surface, exact index angles, the rotary range and the envelope, a rotary word on a dialect without the entry `unsupported`; goldens (after M6.1, M6.4, M6.5) | 12 | |
| M6.14 | Engine, CLI and MCP: `job.run` and `gcode.verify` for rotary setups (the chain, the oracle's kinematics, clearance cylinder and fixtures of both frames; `verify_part` or a 3D part required), the round-trip test IR pose → post → reader → `oracle::fk`, cycle time with rotary rapids, `view.scene` with poses at an index, placement notices on a machine with a rotary axis, `explain` texts; a 4-axis LinuxCNC machine in `machines/` (original data, `ATTRIBUTION.md`) (after M6.6, M6.8: a cut at A ≠ 0 is judged only on the tri-dexel stock; M6.11–M6.13) | 14 | |
| M6.15 | Post: rotary output for Smoothieware as the hardware check decides, goldens (after M6.2, M6.13 and M1.18) | 4 | |
| M6.16 | Desktop UI: rotary workholding, cylinder stock, cylindrical clearance and `rotary_mounted` in the setup editor, the index angle in the operation editor, the 3D view with the rotary axis, the clearance cylinder and the part turned to the selected operation's index; every action a registry command (after M6.14) | 14 | |
| M6.17 | Simulation of rotary programs: M5.49's tri-dexel mesh in `sim.stock`, `sim.advance` and `sim.render_png` for rotary setups, playback with the part turning (after M6.10, M6.14) | 6 | |
| M6.18 | Corpus: the hex bar from round stock (facing at six 60° indices, its `verify_part` a prism generated in code), a square bar with a pocket and holes on four faces, a 3D part machined from 0° and 180°, and a 3-axis job on the machine with its unit mounted; goldens, floors, the injected faults of the exit criteria (after M6.14) | 14 | |
| M6.19 | Owner sign-off: the hex bar cut on the owner's Smoothieware machine with its A axis, and the rotary corpus programs run in LinuxCNC's simulator as the second reference; results in gcode.md (waits on the owner; after M6.15, M6.18) | 4 | |
| M6.20 | Oracle: the tri-dexel sweep's run time (D93): rays that hold no material skipped, a single-interval fast path for the Z rays, a parallel sweep bit-identical to the serial one; it matches or comes close to the heightmap's run time on the M0–M3 corpus, before any table setup moves to the tri-dexel stock (D68) (D33; after M6.7; values (the run-time bound): owner decides in this package) | 8 | |
| M6.21 | Oracle: the tool holder on the heightmap path (table setups, D118): M6.9's holder stack (`oracle::holder`) against stock, part and fixtures; each verify-corpus verdict that changes reviewed one by one and listed in the pull request; with injected faults (D33; after M6.9; values as M6.9's) | 6 | |

Exit criteria:
- [ ] Hex bar from round stock (6 faces at 60° indices): 0 errors; coverage ≥ 99.5 % on every face (M6.18's corpus part, judged by M6.8's per-face coverage; its floor in `expect.json`).
- [ ] Tri-dexel results on cylinder stock and along a fixed axis other than +Z agree with the closed forms within the [oracle.md](oracle.md) §3 bounds, and M5.47's agreement with the heightmap still holds on every M0–M3 corpus case (M6.7's tests).
- [ ] Injected faults: an index rotation below the clearance cylinder gives an error at the right line; A outside its range gives `envelope` (M6.6's tests on hand-written programs; M6.18's on the corpus programs with the fault injected).
- [ ] Round trip: IR pose → post (`ik`) → parser → `oracle::fk` reproduces every pose within 1e-6 mm (M6.14's engine test over every rotary corpus program, against the pose of the joint values as written; M6.4's `fk`∘`ik` tests).
- [ ] Owner hardware sign-off on the owner's Smoothieware machine with its rotary A axis. Before its rotary post is written, Smoothieware's rotary behaviour is verified on that machine (axis word, wrap and rollover, feed units for rotary moves) and recorded in gcode.md. LinuxCNC's simulator serves as the second reference (M6.2 before M6.15; M6.19).

## M7 — Wrapped and simultaneous 4th axis (≈ 430 h, ±100 %)

Blocked by: —

Goal: wrapped 2.5D (geometry unrolled onto a cylinder: engraving, slots, pockets), rotary
roughing and finishing around the A axis, `Simultaneous` blocks, joint-space subdivision,
inverse-time feed output; laser engraving wrapped onto a cylinder (≈ 8 h, after M5's laser and
the wrapped engraving; owner, 2026-11-02).

The 4th axis's full reach is part of M7 (D174; M7.24–M7.47): tool axes that do not cross the
rotary axis (`offset`, `lean` and an axis chosen from the directions that reach each point),
wrapped walls that are parallel or radial, drawings across the seam and regions all the way
round, and cuts past the rotary axis (through features, work from two sides, the material
carried between index positions). Its order is safety first: the tests and limits around the
axis (M7.24–M7.26), the wrapped plane's seam (M7.27–M7.30), the policies with a constant
offset or lean and the walls (M7.31–M7.35), the carried material and what stands on it
(M7.36–M7.40), the accessible policy and the roughing beside it (M7.41–M7.45). Rejected: a
small part in M7 with the rest in a later milestone, and research only.

The design is [architecture §12.1](architecture.md#121-the-4th-axis-m6-m7); as in M6, a package
that builds on text marked proposed there waits for the owner's answer. M7.6–M7.8, M7.34 and
M7.38 are the oracle's (D33) and land before the generator packages they judge. M7 builds on M6's rotary
setups, tri-dexel stock and rotary post.

| ID | Work package | h | Done |
|---|---|---|---|
| M7.1 | Research, no code: sources for wrapping a drawing onto a cylinder and its footprint error, rotary roughing and finishing, the deviation of joint-linear motion from a straight tip path, and inverse-time feed; from controller documentation, `G93` and the feed of mixed linear and rotary moves on each rotary dialect; into the research repository, what the design relies on into gcode.md | 6 | |
| M7.2 | Owner hardware check: inverse-time feed on the owner's Smoothieware machine (whether `G93` exists, F on every line, the speed it gives on a timed test move) and in LinuxCNC's simulator; recorded in gcode.md (waits on the owner; after M7.1, before M7.11 enables a dialect) | 2 | |
| M7.3 | Shared change (`ir`, the strategy output): a chain type with a `Pose` and joint hints per point beside the fixed-axis chain; `ir::validate` accepts `Simultaneous` blocks, and arcs about a line with the tool axis turning with them (architecture §12.1) | 10 | |
| M7.4 | Shared change (`kin`): the bound on a joint-linear move's deviation from the tip's line for one rotary joint and the split count it gives, joint rates of a move, unwrapping over many turns under hints; tests against densely sampled paths | 8 | |
| M7.5 | Shared change (`job`): validation of `wrapped` (the joint, a cylinder stock or the optional `radius`) and of `simultaneous` with its policies (`radial`), the operation kinds `rotary_rough` and `rotary_finish` with their fields; schemas regenerated (additive, D27); generation still `unsupported_axis_mode` | 6 | |
| M7.6 | Oracle: moves whose tool axis turns: their swept volume on the tri-dexel stock and the checks along them, rotary feed limits, `G93` moves, the tip speed of every move and the reconstructed pose path in the result (D33; after M6.7; before M7.10–M7.16) | 16 | |
| M7.7 | Reference (oracle path, D36): the part a wrapped 2D job is verified against without `verify_part`: the cylinder minus the wrapped removals, walls parallel to the tool axis, its own reading of the wrap (D33; before M7.13) | 12 | |
| M7.8 | Oracle: M5's laser checks on rotary moves (beam on in a rapid, power range, beam on at the end) (D33; after M5's laser checks and M7.6; before M7.18) | 4 | |
| M7.9 | Drop-cutter along any axis (`mesh`): the index queried about a line, drops along a given unit vector, compared with the +Z results after turning the mesh and with a dense sampling reference | 12 | |
| M7.10 | Post: `Simultaneous` blocks: joint-space subdivision by M7.4's bound with the rounding budget inside `linearize_tol`, unwrapped rotary words, an arc about a part-side joint's axis as one line, no rotary word in a G2/G3 block, the rotary range and the envelope along a move; a feed move with rotary motion is an error until M7.11 (after M7.3, M7.4) | 12 | |
| M7.11 | Post: inverse-time feed: `G93` around runs of moves with rotary motion and `G94` after them, F on every line with its decimals and the 0.5 % rounding rule, joint rates checked against each joint's `max_feed`; enabled per dialect as verified (after M7.1, M7.10) | 8 | |
| M7.12 | Linking for pose chains: entries along the tool axis, links on the clearance cylinder (the linear axis and the rotary joint at the tangent height), leads on the unrolled plane, feeds lowered to the joints' rates with `feed_limited` (after M7.3, M7.4) | 12 | |
| M7.13 | Wrapping (`strategy::wrap`): the unrolled plane and its map to poses, the 2D strategies (profile, pocket, drill, and M5's engraving where it exists) on it, regions that cross the seam or run all the way around, the footprint error as an error with the largest tool that fits (after M7.3, M7.5, M7.7) | 16 | |
| M7.14 | `rotary_finish`: finishing around the axis with the tool radial: passes along the axis or around it on the radial cutter-location surface, its scallop declared (after M7.3, M7.5, M7.9) | 14 | |
| M7.15 | `rotary_rough`: roughing by radial levels from the cylinder stock down to the part plus allowance (after M7.14) | 12 | |
| M7.16 | Engine, CLI and MCP: wrapped and simultaneous operations through `job.run`, the oracle's inputs, the tests that compare the oracle's reconstructed path and tip speeds with the IR, cycle time of moves with rotary motion, `op.region` and `view.scene` for wrapped operations (after M7.6, M7.10–M7.13) | 12 | |
| M7.17 | Desktop UI: the tool-axis editor for `wrapped` and `simultaneous`, the rotary operations, the wrapped drawing shown on the cylinder, playback of a turning part with a turning tool axis (after M7.16) | 14 | |
| M7.18 | Laser engraving wrapped onto a cylinder: M5's laser operation through M7.13's wrap, focus on the surface (after M5's laser, M7.8, M7.13, M7.22) | 8 | |
| M7.19 | Corpus: a wrapped slot on cylinders of three diameters, a wrapped pocket with an island and a ring of holes, a part roughed and finished around the axis (a cam generated in code), a wrapped laser engraving; goldens, floors, injected faults (a rotary feed above its limit, a rapid inside the clearance cylinder) and the exit-criterion tests (after M7.14–M7.16, M7.18, M7.21) | 14 | |
| M7.20 | Owner sign-off: the wrapped slot and the cam cut on the owner's machine, the corpus programs run in LinuxCNC's simulator; results in gcode.md (waits on the owner; after M7.19) | 6 | |
| M7.21 | Oracle (oracle-only session, D33; assigned by the owner): the tri-dexel sweep's time (D157), findings unchanged on every corpus program, `job.run` of examples 49 and 51 measured before and after (before M7.19) | 10 | |
| M7.22 | Oracle (oracle-only session, D33; assigned by the owner): M5's geometric laser checks (the head against the stock, the beam's track) on rotary moves, which M7.8 refuses by name (D158; before M7.18) | 6 | |
| M7.23 | Oracle (oracle-only session, D33; assigned by the owner): each move's per-point tool-tip spread (the highest and lowest tip speed along it over its average) reported as an info in the result, beside M7.6's tip speeds (D156) | 2 | |
| M7.24 | Below the axis, tests first (D174): indexed cuts past the joint's axis hold as architecture §12.1 says (a slot deeper than the stock's radius, a flat below the centre, a pocket through the middle; depth a height in the operation frame), and `ir` and the post accept a move through the joint's axis with the joint standing still; whatever refuses or clamps is fixed here (after M6's indexed strategies) | 4 | |
| M7.25 | `min_core` (shared change, `job`, then `strategy`): the optional field on wrapped and rotary operations, its default, the named error below it in `wrap`, `rotary_finish` and `rotary_rough`; schemas regenerated (additive, D27); values (the default): owner decides in this package (after M7.13–M7.15) | 4 | |
| M7.26 | Wrapped drill through the diameter: depth along the tool axis, past the joint's axis and out of the far side, the exit declared to linking (after M7.13, M7.24) | 4 | |
| M7.27 | The seam (`strategy::wrap`): curves whose ends coincide modulo the circumference stitched into one, so a region drawn split at the seam is one region; closed and periodic curves told apart (after M7.13) | 6 | |
| M7.28 | Periodic curves: a profile along a curve that runs once round the axis with its side named along the axis, an engraving of a full ring with a blended join, the joint's turn count through the hints (after M7.27) | 6 | |
| M7.29 | Regions all the way round between two periodic curves (a cam track, a wavy band): the planar offset on three periods with the middle one kept, islands, the pocket strategies on it (after M7.28) | 10 | |
| M7.30 | One helix per depth level for a region all the way round on a `Continuous` joint; alternating passes on a limited one (after M7.29) | 4 | |
| M7.31 | Shared change (`job`): the `simultaneous` policies `offset`, `lean` and `accessible` with their fields and ranges, `wrapped.walls`, validation (the least distance from the axis, twice the offset, is the strategies'); schemas regenerated (additive, D27); generation still `unsupported_axis_mode` (after M7.5) | 6 | |
| M7.32 | Off-axis tests (`kin`, post, linking), no new behaviour expected: the deviation bound, the post's parts, inverse time and joint rates on poses whose tool axis misses the joint's axis, against densely sampled paths; the envelope across the joint; links and entries with the tip beside the axis (after M7.10–M7.12) | 4 | |
| M7.33 | `rotary_finish` with `offset` and `lean`: the drop along a line that misses the axis, the reach and the depth relation, the shank and holder rule stated in the height along the tool, the scallop declared (after M7.14, M7.25, M7.31, M7.32) | 10 | |
| M7.34 | Reference (oracle path, D36; oracle-only session, D33; assigned by the owner): the walls of a wrapped removal for `walls: parallel` and `walls: radial` beside M7.7's; values: owner decides in this package (before M7.35) | 8 | |
| M7.35 | Wrapped walls (`strategy::wrap`): `parallel` (the joint at the feature's centre, the linear axis across it reaching the walls) and `radial` (the tool shifted by its radius along the edge's normal), the declared error of a radial wall on an oblique edge (after M7.13, M7.31, M7.34) | 12 | |
| M7.36 | The generator's material carried across the index positions of a setup: a model in slices normal to the joint's axis, what each position removed taken off before the next plans, `material_above` from it; never the oracle's model (D33) (after M6's indexed strategies) | 16 | |
| M7.37 | Through cuts from two sides: the first side stops short by an allowance, the second breaks through with an overlap; several index angles on one operation, or the operations written for the user (shared change, `job`, additive) (after M7.24, M7.36) | 8 | |
| M7.38 | Oracle (oracle-only session, D33; assigned by the owner): whether a program that cuts the part free of its held end, or leaves less than a limit of material connecting it, is a finding, and of which severity; cuts past the joint's axis at an index position judged on the face they belong to; values: owner decides in this package (before M7.39) | 6 | |
| M7.39 | Engine: the generator's `weak_section` warning and its error for a plan that cuts the part free, from M7.36's model (after M7.36, M7.38) | 6 | |
| M7.40 | Wrapped engraving on a part that is not a cylinder: the wrap gives the place along the axis and the angle, the radial drop-cutter the radius, the depth radial below it (after M7.9, M7.13, M7.14) | 8 | |
| M7.41 | Accessible directions (`strategy`): per surface point the band of tool axes across the joint that reach it, from the contact limit in closed form, the lean limit, and drops of cutter, shank and holder at a fixed set of angles against part and fixtures; the places `radial` fails; tests on sections with known bands (after M7.9, M7.31) | 16 | |
| M7.42 | The `accessible` policy in `rotary_finish`: the axis held in the band and smoothed, the joint's rate and reversals, poses from the drop along the chosen axis, chains ending where the band is empty, `unreachable` and `lean_limited` (after M7.33, M7.41) | 16 | |
| M7.43 | Shank and holder against the carried material instead of the whole stock cylinder, for the poses that reach into an undercut; entries from it (after M7.36, M7.42) | 16 | |
| M7.44 | Index angles from the bands: the fewest angles that between them reach every point, as a cover of M7.41's bands, offered for an indexed roughing operation (after M7.41) | 12 | |
| M7.45 | Roughing a part `radial` cannot reach everywhere: radial levels, then Z-level roughing at M7.44's angles on the carried material, in an order that leaves no thin web (after M7.15, M7.36, M7.44) | 12 | |
| M7.46 | Corpus, parts generated in code: a shaft with a dovetail groove and one with a T-slot along the axis, a crank pin between two webs, a thin blade on the axis and the same blade twisted, a blade off the axis, a wheel with backswept vanes (straight, then twisted), a cam with a roller groove wider than its tool, a coarse worm, a keyway with `walls: parallel`, a bar slotted through from two sides; goldens, floors, the area each part reports `unreachable`, injected faults (a tip below `min_core`, a plan that cuts the part free) and the exit-criterion tests (after M7.26, M7.30, M7.35, M7.37, M7.39, M7.42, M7.43, M7.45) | 12 | |
| M7.47 | Owner hardware check, with M7.20: a slot cut from 0° and from 180° (the step measures twice the Y zero's error), a keyway with `walls: parallel`, one pass with an `offset`; results in gcode.md (waits on the owner; after M7.46) | 2 | |

Exit criteria:
- [ ] Wrapped slot on cylinders of 3 diameters: depth error ≤ `tol.gouge`, width error ≤ 0.02 mm (M7.19's three corpus parts, measured by the oracle against M7.7's reference).
- [ ] Every emitted rotary move: the oracle-reconstructed path stays within `linearize_tol` of the IR path (M7.16's engine test over every rotary corpus program, on M7.6's reconstructed path; M7.10's tests of the bound).
- [ ] Inverse-time feed: each move's average tool-tip speed, reconstructed by the oracle, within 1 % of the IR feed (D156; M7.16's engine test on M7.6's tip speeds; M7.11's rounding tests), and each move's per-point spread reported (M7.23).
- [ ] A slot wider than its tool with `walls: parallel`: width error ≤ 0.02 mm at every depth (M7.46's keyway, measured by the oracle against M7.34's reference).
- [ ] Every corpus part with places no tool axis reaches reports them as `unreachable` with their area, at or below the part's recorded value, and nothing is skipped without it (M7.46; M7.42's tests).
- [ ] A bar slotted through from two sides: no gouge on either face, and the plan leaves no web thinner than its allowance before the break-through (M7.46, on M7.36's model; M7.38's finding where the owner defines one).

## Open

Items that belong to no work package yet. Remove an item when a package takes it or it lands.

**Owner decisions and actions**

- The 24 h fuzzing run (M5.31, M5 exit criterion) is outstanding:
  `cargo xtask fuzz --hours 24 --jobs 9` on a machine with at least nine cores (or in rounds with
  fewer `--jobs`), every finding fixed with its regression test or, in the oracle's paths, filed
  as an `oracle` issue (docs/workflow.md, "Fuzzing"). The targets have run for 15 to 20 minutes
  each.
- The reference judges profile isolation bands (oracle session): `pathcraft-reference` (D36, an
  owner path) takes an outside profile to remove everything around its regions, and only for a
  flat end mill, so a setup with a profile's `isolation` passes (M5.9) runs only with a
  `verify_part`, which `job.run` asks for at the operation's `isolation`. Deriving the band the
  passes clear (and a V-bit's grooves) is oracle-path work the owner assigns.
- The oracle's engagement reports `axial_depth 0` for an operation that cuts with a cone (a
  V-bit's isolation, engraving or V-carving): its engagement model takes a flat end mill's
  depth of cut, which a cone's has none of. What it should report for a cone is oracle-path
  work the owner assigns.
- An engraved text's `size` is the font's stated cap height (SVG 1.1 §20.8.3 `cap-height`), and
  the built-in HersheySans1 states 500 units while drawing its capitals 662 units tall, so its
  capitals come out 1.32 times `size` (`36-engrave-text`: 7.9 mm for size 6). Whether the
  reader should measure the drawn capitals where a font states a smaller cap height is the
  owner's.
- The oracle's radial engagement on rotary setups (oracle session): it is measured on the
  heightmap, and a rotary setup is judged on the tri-dexel stock (D68), so the oracle refuses
  operation spans there and no M6 or M7 package measures it. `job.run` passes none for a rotary
  setup and warns `engagement_not_measured` at each operation that declares a target (M6.14).
- A V-bit leaves its groove by a feed move: the oracle sweeps every rapid as the cylinder of
  the cutter's body from its tip (oracle.md §2), which a cone's own groove does not hold, so
  `vcarve` ends each chain with a move up to the stock top at the plunge feed. Whether a
  straight rapid up along the axis may be swept as the cone is the owner's (the oracle's
  paths).
- oracle.md §5 on corpus parts of one job (oracle session): `expect.json` `setup` names the
  setup a part runs, and `job` may name another part's job as `../<part>/job.json`, which the
  harness reads and keeps inside `corpus/` (M5.41's `47-inlay-pocket` and `48-inlay-plug`, the
  latter with no `job.json`); §5 still says each part directory holds `job.json` and that no
  code reads `job`, and its part list lacks 47 and 48.
- Publishing the docs site (M5.33): CI builds it from every commit and keeps it as the `docs-site`
  artifact only. Where it goes (GitHub Pages, which the public repository can use, or another host),
  under which address, and from which branch or tag is the owner's decision; publishing adds a
  deploy job with its own permissions.
- Research repository (D34): `pathcraft-cam/pathcraft-research` holds its scaffold and the LinuxCNC
  dialect facts; the owner pushes the `local/research/` notes. Until then agents put new facts in
  commit messages.
- GRBL 1.1 sign-off path (no hardware, no official simulator): decide before M5's GRBL acceptance (the M5.26 checklist), for example an
  Arduino Uno with a CNC shield (~€20–30) for acceptance and a real machine for "parts cut".
- Release signing: v1.0 ships unsigned (owner, 2026-11-03; M5, "Release packaging"). If users ask
  for it or a sponsor pays: macOS needs the Apple Developer Program (99 USD a year, notarisation
  included); for Windows, SignPath Foundation (free; needs a public repository, a reputation and
  OSI licences for all components, which may question the Ubuntu Font Licence of egui's font;
  publisher "SignPath Foundation"), a Certum open-source certificate (about €30–70 a year plus a
  smart card, signed by hand, not in CI) or a commercial OV certificate (about €100–400 a year).
  Azure Artifact Signing is not open to individuals outside the USA and Canada.
- Windows C runtime (M5.28): `.cargo/config.toml` links it statically for
  `x86_64-pc-windows-msvc` (`+crt-static`), not checked on a clean Windows. On a clean Windows without the
  Visual C++ Redistributable (the owner, or a Windows runner), `cargo xtask dist`'s zip must start
  both executables; `aarch64-pc-windows-msvc` has no such setting.
- macOS: the objc2 crates are generated from Apple SDK headers, whose Xcode licence may bear on
  redistribution, and `dispatch` 0.2.0 ships no licence file (ATTRIBUTION.md, "Desktop UI").
  Deferred to before the first macOS release (M5); nothing is distributed for macOS until then.
  M5.29's `.app` and `.dmg` wait on it: `[package.metadata.packager.macos]` of `apps/pathcraft`
  is prepared, and `cargo xtask package` refuses `app` and `dmg` until the owner has decided.
- The AppImage's runtime and `AppRun` (AppImageKit `5735cc5`, put in by linuxdeploy's
  appimagetool) are MIT, with squashfuse (BSD-2-Clause) linked in, and by the runtime's build
  script also liblzma of xz and libappimage's hash library, whose licences are unread
  (ATTRIBUTION.md, "Build tools"). The owner decides whether the AppImage ships, with those
  notices added to it (and which xz the runtime holds found out), or is left to v1.x; until then
  `cargo xtask package` builds and checks it but it is not a release asset.
- D42: whether automatic recalculation is fast enough for large jobs (manual until then), and how
  much simulation and verification productive use needs.
- Patent freedom-to-operate review before adaptive Stage B (the owner commissions it).
- A laser-only machine (an engraver without a spindle): `spindle` is required in
  `pathcraft.machine/1`, so the machine library's laser machines are routers with a spindle and a
  laser module; a machine without a spindle needs a format change (D27).
- Milling files on a GRBL machine with a laser name no `$32=0`, though GRBL's laser mode
  must be off for a spindle ([gcode.md](gcode.md) §1 "Laser"); naming it changes every GRBL
  golden of such machines. Air assist (coolant words in a laser file) is refused, not modelled.
- Laser work (M5.13) leaves open: spindle and laser operations in one setup, and two lasers in
  one (each `unsupported`; a setup per head instead); and laser plans in the session's plan
  cache.
- Projected laser lines (M5.15) leave open: the laser head is checked against the stock box
  (the engine's verification part for a laser setup), so a projected surface deeper than
  `focus_distance` below the stock top is `head_contact`; a projected `laser_fill`.
- Owner review of [oracle.md](oracle.md), including the multi-axis changes.
- Oracle (M0.7) points for the owner, where oracle.md leaves the implementation a choice: the
  per-triangle depth of the exact check (how deep the part surface reaches into the cutter; it
  can under-read an inside-corner gouge by up to √2); the extra inputs `start` (tool position
  before the first move) and the per-file tool of a split job; which parser warnings besides
  those listed in §2 step 1 block (`W-LIMIT` does, the others warn); "rapids across the part"
  read as rapids whose footprint overlaps the stock or part box; `allowance_xy` as a dilation of
  the part's height field; ignore regions as XY rectangles.
- A `linuxcnc` reader profile with LC-G's own arc tolerance (owner path, `crates/gcode/`); the
  engine reads LinuxCNC output with the stricter RS274NGC profile (0.002 mm). Deferred: only
  hand-written LinuxCNC files need it.
- D124's spindle-nose mark: an optional `holder_top_is_spindle_nose` on the tool (additive,
  D27), so that complete holder data ends the body at its top; adding a field to `Tool` or
  `HolderSection` touches the struct literals in oracle tests and `crates/reference`, so it needs
  `Default`-based literals there first (an oracle-only change) or an `oracle-mixed` pull request
  the owner labels.

**Dependencies and releases**

- `miniz_oxide` 0.9 waits until `png` and `flate2` use it (one version in the graph).
- Verify the citations marked "Not verified" in `local/research/` before an algorithm relies on
  them, and the controller facts in the dialect open items (FluidNC, GRBL M6).
- PR template: the clean-room statement from CONTRIBUTING.md as a checkbox.
- Installers (M5.29): the NSIS setup has been compiled by makensis on Linux from stand-in
  executables only; on the first Windows build, read the COPYING of the NSIS 3.09 that
  cargo-packager downloads there, and install, start, uninstall and use the PATH option on a
  clean Windows (the release workflow's upgrade test runs the setup silently, which installs
  the default components only). The AppImage starts the desktop app only; `pathcraft-cli` is
  inside it but not on the PATH.
- Release workflow (M5.30; docs/workflow.md, "Releases"): it has never run, because no tag has
  been pushed. Rehearse it with a `v0.0.0` tag before the v1.0 tag. Checked only locally, on
  Linux: two separate builds of the executables, the `.deb` and the zip give the same bytes, the
  NSIS setup compiled twice from stand-in executables is the same, and the `.deb` upgrade script
  passes on the real package. Not checked anywhere: the workflow file itself (`actionlint` was
  not available; the YAML parses and its shell steps pass `shellcheck`), every Windows step
  (cargo-packager and NSIS on the runner, `upgrade-nsis.ps1`), and whether two Windows builds
  give the same executables: if the comparison fails there on the linker's time stamp,
  `-C link-arg=/Brepro` beside `+crt-static` in `.cargo/config.toml` is the first thing to try.
  Both builders are the same runner image with the same paths, so the comparison does not show
  that a build in another directory or with another linker gives the same bytes. The upgrade
  from an older version runs for the first time with the second release. The workflow uses
  GitHub's own Linux and Windows runners (four builds of 20 to 40 minutes each, estimated).

**Import and G-code reading**

- STEP meshes are dense where the triangle bound is loose (the cross term on cones, the sampled
  bounds of B-spline surfaces; `nist_ctc_02`: 1.3 M triangles, 4 s). A bound for developable
  surfaces by their rulings would cut the count at the same tolerance.
- 3MF objects in other model parts (the production extension's `path`) are an import error;
  reading them waits for a user.
- G-code reader: G53 moves need `Machine::wcs_origin`; G28/G30 motion is rejected (`E-REFPOS`).
  PathCraft emits neither (D26); only foreign files are affected.

**3D strategies**

- Constant-scallop waterline levels are a generator option D54 left open: at step-down 1.0 mm
  the waterline leaves normal cusps above scallop_max + tol between 45° and about 51° (the
  corpus job of `17-hemisphere-r25`, the D53 job, steps down 0.8 mm).
- The oracle's allowance dilation when `allowance_xy` is not a whole number of cells (oracle
  path, D84): dilated from part cell centres, it can under-reach by up to a cell.
- `dropcutter` is bounded by the stock (the strategy takes regions too, architecture §3); a
  boundary from a drawing's regions waits for a user.
- Drop-cutter finishing certifies moves exactly where the widened cutter's bound holds, else by
  mid and quarter points; extending `DropCutter::above_along` (exact for level moves) to sloped
  moves would certify every move of a pass.
- Waterline refuses a whole operation whose stock depth exceeds the stickout, or the flute
  length with a shank wider than the cutter; dropping the shank and holder onto the part per
  loop, as drop-cutter finishing does (`dropcutter::body`), would accept the jobs where they
  stay clear and report the loops they lift.
- Waterline: of the free space between the CL-net's nodes (`waterline::narrow` finds, traces
  or reports it), two kinds get neither a loop nor a diagnostic: open space that holds no node
  (only a rounded cutter's tip enters it, by at most spacing² / (8 · radius)), and the end of a
  taper (two walls closing to the tool's width) narrower than the finer net that traces it (in a
  slot tapering from 7 to 5.5 mm under a 6 mm cutter the loops stop at y = 2.91 where the tool
  fits to about y = 3.28, and the warning names only 0.563 mm² a level). The space out of
  reach is found on the net's nodes, so a blind slot shorter than about 1.4 tool radii plus the
  spacing is not named, and an inside corner is named only where a loop stays slack beside it
  (`waterline::tighten`).
  Every loop ends with a feed up to the stock top; the in-process material
  (`strategy::material`), which a `rest` raster reads, would let it and a plain raster stop lower.
- Oracle run time for rounded cutters (oracle path): one waterline loop of about 200 moves takes
  about 90 s with a bull-nose in the test build; the waterline tests are the suite's slowest.
- Adaptive Z-level roughing of `17-hemisphere-r25` (8 mm flat, allowances 0.4, from the corpus
  stock to the block) fails at stepover 0.15 and step-down 0.5: "the level at z = -15:
  offsetting failed to close a curve near (0.28, 35.01)". The spur that stopped z = -14.5 goes
  under the offset's spur rule (runs of zero area within 5e-4 mm); the cause at z = -15 is not
  known. The other stepovers (0.2, 0.25) and step-down 1.0 plan.
- An offset can still come back as a curve that crosses itself at a point between its vertices,
  without an error: `pinched_cases()` case 358 of `crates/geom/src/offset/tests.rs` (a run of
  short arcs of about the tool's radius, shrunk by 4), the one invalid offset the test
  `offsets_of_the_comparison_cases_are_valid_regions` keeps listed. Golden rule 2 wants an
  error or a valid region; checking the curves an offset builds for crossings is the fix to try.
- M2l.21's second half (offset rings grown from the part, clipped to the stock) stays open,
  pending the owner: on 18–20 they don't pay, the pass along the stock edge and the joins along
  it at the cut feed cost more than the retracts they save (measured in #265).

**Rest machining and feed modulation**

- `op.region` shades a rest pocket's whole regions, not what the rest pass cuts
  (`strategy::area` takes no `rest`). A crumb standing only within the 0.01 mm ring at a tool's
  edge is not seen by `material_top` (the oracle would block such a program, never pass it).
- A modulated move runs at the scale of its highest engagement, so a long edge ending in a corner
  runs at the corner's feed along its whole length; splitting moves would change the paths.
  Splitting at every engagement change would save at most 0.7–3.3 % of a job's cycle time on
  the seven corpus pocket jobs (feed time only, before block and acceleration cost); what is
  left to gain is an even chip load along a wall that ends in a corner.
- `geom::difference` and `engagement::along_removing` cost a boolean per move over the touched
  material, so taking many moves out of one region is quadratic in the number of moves
  (`MAX_FEED_SAMPLES` caps feed modulation with `too_large`).
- A Z-level rest's time is dominated by the section (`regions_at`) when the earlier cuts are
  rounded, which gets no reuse.
- Keep-down links for rest passes opened in air: a pocket links a piece's levels under
  `keep_down` (`pocket_links`), but a pass opened in air (`pocket::leftover::open`) ends away
  from where the next level's starts, so the descent onto the next level does not apply to it.
  A link along the dropped air stretch and down at the next level's start, both in air, would
  save that retract.
- A rest pass is opened in air only at a closed ring's longest air stretch and at an open
  pass's ends (`pocket::leftover::open`). Offset rings linked outwards start on the innermost
  ring, in material, and the air on their outer ring (a corner's arc) is still cut through, as
  is air inside a zigzag; opening those needs a split chain or another ring order. On the corpus
  that is the notch of `27-rest-notch` and the four multi-ring pieces of `32-vcarve-flat-drawing`
  (4 and 16 of 20 and 36 entries still from above).
- A plain pocket skips only its top levels that hold no material within its tool's reach
  (`pocket::Cleared`). A level the earlier operations cleared in part is cut whole: dropping
  the passes whose sweep meets no material is safe by the same argument but needs a test of a
  pass's sweep against the section and changes linking within the level. The levels also stay
  where the stock top puts them, so the first level a pocket cuts after a skip can be thin;
  spacing them from the material's top needs a safe top (the bounded heightfield) and moves the
  levels of every pocket after a facing.

**Adaptive clearing (`strategy::adaptive`)**

- `geom::difference` fails to close a boundary where a corner of one boundary pokes less
  than `END_SNAP` across a side of the other, close to that side's own corner: both crossings
  snap to the corner (`isect`'s `runs_together`), and the piece from it to the next crossing,
  2.2e-6 mm long, lies within `ON_EPS` of the other boundary with no piece of that boundary to
  match. Reproducer: A = [(0, 0) bulge 0.1528584806485802, (8, 0), (8, 5)], B = [(0, −4),
  (8.000000389744462, −0.00354164236943509) bulge −0.15285847188082852,
  (1.1745118064938276e-6, 1.841351305573887e-6)], A less B; without that snap it closes.
- Path length and time against offset pocketing at the same stepover, both with feed modulation
  (the first level of the seven test shapes, 6 mm tool, target 90°, stepover 0.2): 1.3 to 2.5
  times the length and 1.05 to 1.8 times the time. Adaptive writes a move in parts where its
  chip load changes; offset pocketing gives each whole move the feed of its heaviest place, and
  against offset pocketing with its moves cut the same way adaptive takes 1.25 to 2.05 times
  the time. The cycle-time estimate of the posted programs (`engine::cycle_time`, the example
  job's machine, one level 1.5 mm deep, entries and retracts included) gives 1.15 to 1.95
  times: on a machine the time follows the path length, since the feed scale of a move in
  cleared space is mostly out of the reach of its acceleration. So M4's second exit criterion
  (≤ 0.9 times the offset cycle time) is not met by Stage A as built, and loops of no shape
  can meet it at one depth: at equal chip load a full-width cut costs offset pocketing no feed
  beyond 90° of engagement, while a trochoid within the target removes a fraction of that per
  length of path, and its pitch is bound by the cusp beside the last circle
  (`adaptive::walk`).
- No test bounds the time a plan takes (it is cancellable); only the pass count is capped
  (`MAX_RINGS`, refused from the region's size before a pass is built).
- Entries into closed material are two vertical plunges, since a level move after a ramp or a
  helix reads a full slot (D71): neither leaves a level floor beyond its last footprint. A helix
  that closes with a level lap would; linking has none. A tool that cannot plunge needs an open side or a hole; a
  drawing's region open to the stock's edge is entered from outside only where one of its passes
  runs in air or within two tool diameters of it.
- A part of a region less than twice the corner radius wider than the tool (6.6 mm for a
  6 mm tool at the default) gets no pass, although circles down to 0.1 mm would fit from
  6.2 mm: a neck that narrow is reported with the corners, a region that narrow is not cut.
- The engagement is kept at the samples (0.03 tool radii apart, 2° of turn on arcs) less 1.5°,
  with samples added between two where the slopes beside them would pass that
  (`adaptive::walk`); at 0.01 mm the seven test shapes read nothing above it. The
  oracle reads more (a ring 0.035 mm outside the edge on a 0.05 mm grid): on a 24 × 16 mm
  pocket 3 mm deep in two levels, 6 mm tool, target 90°, 91.3° where the plan says 88.4°, within
  the D71 limit by 3.7° (`engine::engagement_tests`). On the corpus pockets (`corpus/23-*` to
  `26-*`, `engine::corpus_m4_tests`) it reads 91.8° to 93.7°.
- `op.region` shades an adaptive operation with its pocket's area; the slivers its corner
  radius leaves in the walls' corners (reported as `engagement_limited`) are not cut out of it.
- Corner cleanup: the slivers the wall pass's corner radius leaves inside the tool's reach are
  reported but not cut. On `corpus/25-adaptive-sharp` (a triangle with corners of 32°, 39° and
  109°, 6 mm tool, 3 mm deep) the oracle finds 15 `unexpected_leftover`, up to 3 mm high, the
  largest 2.3 mm², and 99.87 % coverage; the part's floors hold them. A pass into each corner
  within the target would cut them.
- Adaptive planning time is not bounded by a test and grows with the loops a level needs: a
  pocket up to 50 × 40 mm around a round island, 4–8 mm tools, target 40°–90°, stepover 0.05–0.25
  plans in up to 3.4 s (1000 random layouts, 0.4 s on average;
  `strategy/examples/adaptive_island_bench`). Most of that is `geom::difference` and the
  engagement measurements.
- Z-level roughing with adaptive passes (`zlevel.adaptive`, `strategy::zlevel::adaptive`)
  against offset passes at the default stepovers (0.2 and 0.4), 6 mm tool, target 90°: on the
  stepped test part (two bosses, 40 × 30 × 10 mm, six levels) 2.7 times the path and 2.1 times
  the time at the cut feed with feed modulation, 2.2 times the `job.run` cycle-time estimate
  (350 s against 161 s); `corpus/18-stepped-bosses` through `job.run` 2.3 times (2413 s
  against 1035 s), and 1.27 times (1313 s) with the adaptive stepover at 0.4. A level open
  beside the stock is planned both from the stock's edge inwards and as closed material, and
  the cheaper kept. The part cuts the passes around the stock into pieces, which are linked
  round its walls without a retract where a link through what the level has cut, or in air
  beside the stock, costs less than a new chain; where a boss's band stands between two pieces,
  a bridge along one of the region's passes round the boss's cleared sides opens the way. What
  stays apart keeps a chain of its own: nested pieces open towards a boss whose way round it,
  even over a bridge, is longer than a link's budget (the chain cost is still a proxy for the
  machine's retract), and the pieces between two bosses: one to seven chains a level on the
  corpus part (55 at stepover 0.2, 35 at 0.4). There at stepover 0.2 six of the fourteen levels
  stay closed, each entered with two plunges and a trochoidal groove: their passes from the
  stock's edge are longer than the closed material's. Taking ready pieces of the next passes
  first where they are nearer (down a column between two walls, a short link each) saved under
  1 % of the cycle and is not built.
- Closed material at a Z-level is entered with two plunges on every level, also where the
  level above was entered at the same place: one plunge per level would need the pair's first
  hole drilled through the levels below (a deeper plunge than the entries of D71).
- A fixture within reach of the band beside the stock turns the edge entries off for the whole
  operation, also on the levels above the fixture's top.
- The oracle reads 94.8° on `corpus/18-stepped-bosses` with adaptive passes at stepover 0.2
  and 93.2° at 0.4 (target 90°), and 90.6° on the stepped test part: within the D71 limit by
  0.2°. No corpus job uses adaptive passes on levels.
- The in-process material's section after Z-level roughing with adaptive passes whose levels
  are planned as closed material takes up to 4.3 s a height at a tolerance of 0.01 mm and
  2.2 s at 0.05 mm (release build; the stepped test part so planned, most of the time in the
  arrangements of the union's leaves), and an operation that reads it pays that on every
  level.
- Adaptive passes on Z-levels take a flat end mill only and not `rest`; the area named for a
  part of a level's region too narrow for a pass is `rest::pieces`' estimate (36 mm² for a
  channel of 67 mm² in the tests). Material a level above left that a lower level would cut is
  cut a step at a time from the top with the lower level's region; where those steps cut part
  of what a level above reported as unreachable, that warning still names its whole area, and
  what the steps cannot cut is kept off and reported, with no plan to cut it later. The check
  reads only a level's own material: material an earlier setup left hanging over a void (a
  flipped setup) drops out of what the next level is checked against, and a pass through the
  void under it is not measured, so a lower level can still cut it deeper than a step.

**V-carving (`strategy::vcarve`)**

- A V-carving with a tip flat (`tip_d` above 0) has no part the reference derives
  (`pathcraft-reference`), so such a setup needs its `verify_part`.
- Flat-bottom mode (`vcarve.flat_bottom`): the bit clears no floor beyond its corners. What
  the end mills leave beyond the corner allowance (`strategy::vcarve::flat::CORNER`) or a
  step of the bit stays, under the slope the bit's offset pass cuts over it, and is reported; the
  bit's corner passes run at a spacing of a sharp tip's (0.01 mm at 90°), and offset passes
  of a tip flat that would clear wider floor are not built. The clearing pockets take their wall allowance
  `F·tan(angle/2)` as a number in `heights.allowance_xy` (the editor's preset works it out):
  nothing derives it from the bit, and a pocket cut with too small an allowance is found by
  the oracle against `verify_part`, not by the plan. The pockets keep the full allowance on
  every level, so the bit cuts the whole wedge along the walls; pockets that step in with
  the wall's slope are not built. Every offset curve is entered by a plunge to its level.
- V-carving in the app: while its contours are chosen in the 3D view, no cut region is shown
  (`op.region` covers profile, pocket, adaptive clearing, drilling and thread milling; the banner
  says so). The
  carving's editor opens the floor's two pockets with the job's largest and smallest flat end
  mills; it does not ask which end mill reaches which corner.
  
**Medial axis (`geom::medial`)**

- A valid region is not resolved where the axis turns around the centre of a convex arc that
  ends in a shallow convex corner: the bisector of the arc and the corner's other side is a
  parabola with the centre as its focus, and the check that the points of neighbouring triangles
  follow each other along the axis fails at every spacing. The error is
  `UnresolvedCause::Resolution` at the arc's centre (never a guessed axis). 4 of 2063 valid
  random outlines of 3 to 8 vertices with bulges up to ±1.2
  (`arbitrary_boundaries_give_an_axis_or_an_error` run for 12 000 rounds: 4336, 5437, 6154 and
  7634); the first is pinned in `bad_input_is_an_error_with_a_place`. Halving the spans around
  such a failure, besides adding the points' feet, resolves two of the four and breaks another.
- Two more kinds of valid region end the same way, as `UnresolvedCause::Resolution`: a keyhole
  whose slot is narrower than 0.003 of the disc's radius (9 of 200 random ones; none of 400
  from 0.003 to 0.02), and a star with a small polygon hole near its middle (3 of 2000 random
  ones, rounds 102, 766 and 1003 of `holed_star` from the seed of
  `stars_with_small_polygon_holes_have_the_axis_properties`).

**Cone cutters (`strategy::chamfer`)**

- Linking has no way out of a cut for a cone cutter: a rapid is judged as the cylinder of the
  cutter's body radius from its tip (oracle.md §2, "Rapids"), so a retract from the depth of a
  cone's own cut is `rapid_contact`. Each cone operation ends its chains with a feed move up to
  the material's top instead (`strategy::feed_out`) and refuses lead-outs. A shared feed-out to
  the material top in linking, for cone cutters, would replace the per-strategy exits and allow
  lead-outs.
- The part derived from a drawing (D36, `reference::derive`, an owner path) has no bevel, so a
  setup with a `chamfer` needs `verify_part` (`unsupported` at `verify_part` without it). An arm
  for `chamfer` in the reference is the owner's to assign.
- `chamfer` bevels edges at the stock top only (a `heights.top` other than it is
  `unsupported`): above a lower edge the cone widens into whatever stands higher beside it (a
  counterbore's wall around the hole at its floor, a boss beside a taller boss). Reading the
  in-process material for the cone above the edge would allow edges below the stock top and
  report such walls when planning. It sees only the selected regions: an unselected island
  beside an edge is not avoided (as in `profile`).
- `op.region` shows no cut area for `chamfer` (`unsupported`).

**Thread milling (`strategy::thread`)**

- thread: a thread top below the stock top (material above the thread) is `unsupported`. The
  helix would stop with the top tooth's groove at or below `heights.top` and leave radially, as
  at the bottom; the one-pitch runout band there is excused by the verifier (D103).
- thread: the strategy computes the flank interference of its helix and refuses a thread mill
  whose interference exceeds a strategy constant (proposed 0.008 mm, under the verifier's gouge
  tolerance), rather than leaving it to the verifier. A disc tooth in a helical groove cuts past
  its own section on the flanks, more for a larger tooth on a smaller circle. The interference
  peaks where the tooth reaches full depth, and by screw invariance it is the depth of one tool
  pose against the thread's wall over (θ, s), a two-dimensional maximum; a half-circle lead or a
  radial entry reaches no deeper than the helix. Measured on M6 × 1 (the 2-D meridian depth of
  the ISO 68-1 nut into the tool's solid of revolution): a crest of Ø 4.8 on a circle of 0.6 mm
  0.027 mm, Ø 3.2 on 1.4 mm 0.0072 mm, Ø 2.4 on 1.8 mm 0.0042 mm.

**Desktop UI, engine and front ends**

- *Replace file…* (M2n.3): the note in an operation's editor that says why the replacement
  switched it off lasts for the session only. The job records no reason, so after the job is
  opened again only the `selection_stale` warning names the operation; a reason kept in the
  job would be a format field.
- Two parts of the job format no editor writes and no package takes (the format-parity test,
  `crates/ui-egui/src/editors/tests/format_parity.rs`): a setup's declared regions
  (`verify_ignore`, D141) in the setup editor, and lasers in the tool library.
- Playing back a thread's region (M5.49, D92) is slow. Sending and meshing only the changed
  tiles (`take_changed_region`) and a size accessor on the oracle's player would address it;
  so would a mesh per tile. Measured on the M6 × 1 tapped block in the review of #613:
  - about 0.35 s a step while the thread is cut: `sim.advance` takes 252–324 ms on 45 of its
    63 steps, sending the whole region (6.4 MB of base64) each time, plus about 64 ms in the
    view;
  - a mesh takes about 1 s to build (off the frame);
  - a seek back with a whole result takes 3.3 s (step 63 to 40), and 19.4 s on a program of
    150 000 steps (to 100 000), inside the frame, because a keyframe's player replays the
    region's move log.
- A keyframe's player carries the region's tiles and move log, which the oracle does not
  size: `engine::play` estimates them from the timeline (the tiles and tile references the
  thread mills' moves add, as the oracle adds them; 128 bytes a logged move, an arc as the
  oracle's fine chords). The estimate is not a proven bound: measured against single clones it
  was 32 % (M6 block) to 68 % (200 000 thread-mill moves) above. An accessor on `StockPlayer` would make the budget exact (an oracle path, the
  owner's): issue #618, `StockPlayer::memory_bytes`.
- `sim.stock` with `at_many` gives every stock its whole region. Only the oracle's snapshot
  budget bounds the response (about 0.8 GB of base64 on the M6 block), not `max_stocks`.
- Where the thread region meets the grid, the grid's squares are left out by their centres
  while the region keeps its own lattice, so slivers or slits may show along that border.
- The preferences M2i leaves for later (the owner, 2026-12-13, in this order): export naming
  (the file extension per machine, the export folder, a file name pattern, opening the folder
  afterwards); the 3D view's navigation (the mouse mapping of orbit, pan and zoom, inverted zoom,
  the view a job opens in) and its look (grid and axes, the stock's transparency, the toolpath's
  line width, a palette for colour-blind users); the theme and the UI's scale; the simulation
  (playback speed, the stock's resolution, the holder shown); performance (calculation threads,
  calculating on every edit or on *Calculate*); finer units (decimal places, the feed per tooth
  beside the feed); then language, editable shortcuts and the sender's connections. None may
  change a program (D120).
- D120's test covers a part of the corpus: `preferences_never_change_a_program` runs corpus jobs
  06, 07, 09 and 23 (17 is left out for its run time) and
  `the_library_preferences_never_change_a_program` runs 07. M2i's exit criterion names the
  corpus jobs, so it stays open until the test runs every corpus job.
- Whether laser heads in a tool library follow D119 (a `library` on a job's laser, groups in the
  library) is open; M2i covers tools only.
- *Save as…* of a built-in example (M5.28) keeps its relative part paths and warns
  (`part_paths_relative`), but copies no part file beside the new job, so the saved job finds no
  part until the user imports one; copying them needs a decision on where `job.save` may write.
- Files: winit 0.30's Wayland backend passes no dropped files; the file dialogs have no parent
  window and block the UI thread; an example opened from a `$PATHCRAFT_EXAMPLES` directory saves into it.
- Screen-reader support (eframe's `accesskit`, which pulls zbus and an async runtime on Linux) is
  off; decide before beta. Pixel snapshot tests are not in CI (an M2b exit criterion);
  `crates/ui-egui/examples/view3d_bench.rs` checks the 3D view by hand on a wgpu adapter.
- Some single steps check no cancellation token: a Z-level face's opening (up to about 0.3 s on
  `17-hemisphere-r25`), the waterline's net and a raster interval's trace (about 0.2 s and
  0.25 s on its D53 job), and in the oracle the rasterising of the part (about 0.1 s on
  `17-hemisphere-r25`).
- The engine keeps an imported part per placement (`engine::parts_cache`), so a part turned or
  moved (the *Arrange* group, *Move / turn*) is imported again: a large STEP part is tessellated
  again in the `view.scene` that follows. `part.transform` and `op.region` are not long commands,
  so one that has to import a large part (a session that has not imported it yet) holds the
  window. A cancelled `view.scene` leaves the 3D view empty until the job or the setup changes.
- After an edit, Calculate's time is the oracle's (95–99 % of the run on the 3D corpus jobs): it
  verifies the setup's whole program again, while only the operations the edit reaches are
  planned again (`engine::plan_cache`). The oracle's speed is the owner's (oracle path).
- The CLI and MCP cannot cancel a command (no request or signal sets the token).
- While a long command runs, the job tree is greyed under its overlay and the inspector is
  disabled, so a node cannot be selected to look at it meanwhile (selecting one may run
  `job.validate`).
- Playback on `17-hemisphere-r25`: a seek back takes up to about 0.4 s (the keyframes end 2048
  steps apart), and 100× plays at about 67× (the clock waits for the stock).
- Simulation bar: at 800 × 600 it covers most of the canvas; a bar that folds to its timeline is
  open.
- *Arrange*: its buttons have no keyboard shortcuts, and the control channel's `ui.state` reports
  neither *Lay flat* nor *Move / turn* (nor the geometry selection mode). *Move / turn*'s grid
  follows the zoom rather than a preference; a turn reads the pointer's angle on screen about the
  part's centre, which on a strongly foreshortened ring is not the angle along the ring; its
  pivot is the part's box centre in the frame the view shows, which differs from
  `part.transform`'s default `centre` (the box in the job frame) for a setup whose orientation is
  not a quarter-turn one.
- A finding in a failing program that has only a line selects no operation.
- Parallel work (M2e.12) covers drop-cutter passes, waterline levels and Z-level faces. Still
  sequential: the operations of a setup (only those that read no in-process material are
  independent), a drop-cutter rest pass's split against the material, a rest pocket's sections,
  the Z-level material chain itself, and the oracle (its heightmap sweep and exact check are
  the oracle session's). `job.run` runs one setup, so setups gain nothing yet.
- Verifying a foreign G-code file from the UI (`gcode.verify` works from the CLI and MCP).
- Editors: an editor for fixtures.
- Placement notices cover the selected setup only (D59).
- `engine::explain` reaches only the desktop UI; giving it to the CLI and MCP (a command, or a
  field of `CommandError`) is a format decision.
- Control channel: no method to switch tabs or click widgets.
- MCP structured tool output (`outputSchema`, `structuredContent`), once a client needs it.
- Several open jobs by handle, and editing from the CLI, wait until a front end needs them
  (architecture §9).
- Machine format and posts: a spindle's `control` is read by no post (an `on_off` or `manual`
  spindle, such as the library's trim router, still gets an S word, which only names the speed to
  set), a spindle with discrete speeds (a trim router's dial) has no field, and a machine whose
  controller handles M6 (LinuxCNC) still gets one file per tool until a post writes M6.
- engine `cycle_time.rs` `positive()` accepts a subnormal `max_feed`, so a rate ratio can come
  out infinite (found in M7.4's review).
- Lasers in the app (M2m.3) leave open: the library window does not edit a library's lasers,
  and a job's laser cannot be saved to a library (*Add laser head* copies from a library only).
- *Select geometry* on a solid's faces drops the job's face entries the scene does not name
  (`geometry_mode::start_of_faces`), and *Done* writes the list without them (rule 2). The edges
  keep theirs with a banner note (M2j.17); the faces should do the same.

**Nesting** (the job format of M5.17; architecture §3 "Nesting")

- An index selection (`curves`, `regions`) on a part with several instances in a setup is
  `unsupported`. To mean "these curves of every instance", `strategy::planar` and the
  reference's own reading (`reference::select`, an owner path, D36) both have to read it so.
- `job.nest` places each part once by sparrow's left-bottom-fill construction and keeps the
  first attempt that places every instance; it does not compact the layout. sparrow's
  strip-length optimiser would pack denser but takes no holes (its collision tracker knows only
  other items and the strip's exterior): compaction on a sheet with holes needs that upstream,
  or a search of PathCraft's own. The owner accepted the uncompacted layout for v1 and left
  denser packing to v1.x (2026-11-23).
- The separation is one number for the whole setup (the largest tool machining any packed part);
  a separation per pair of parts from the tools that cut each would pack parts cut with small
  tools closer.
- A fixture is a hole of the sheet wherever its footprint is, whatever its height (a clamp
  under the stock included).
- A keep-out or a flaw is a box. A flaw with an outline (a polygon standing along the
  placements' axis) is a further shape variant, an additive change.
- The part the oracle derives for a 2D job (D36, `reference::derive`, an owner path) takes each
  profile to remove everything outside its own part, so on a sheet of several profiled parts the
  other parts' instances are neither protected by it nor counted as kept: a cut into them is no
  gouge there, and they and the sheet between them are leftover (`21-nest-sheet`: 10 warnings,
  17 % coverage). `corpus_nest_tests` checks the corpus sheet against the stock with every
  instance standing (built with the reference's own derivation); a derived part that keeps every
  part's instances is the owner's to decide.
- A solid part on a sheet is a neighbour only: `profile` reads drawings, so a mesh or STEP
  part's instances are not cut out (a profile of a solid's silhouette, M5.18's outline, would).
- The job tree lists no instances, and the nesting editor (`crate::nest`) has no row of its own:
  instances are shown and picked in the 3D view, and nested from the Geometry tab.

**Engraving** (`strategy::engrave`, M5.3)

- An engraving on a drawing is verified against the setup's `verify_part` only: the reference
  (`pathcraft-reference`, an owner path, D36) derives no part for `engrave`, so a setup with an
  engraving and no 3D model of the engraved shape is `unsupported` and writes no G-code. The owner
  chose (D75, issue #328) that the reference derives the engraved part, in an oracle-only package
  the owner assigns; until then `verify_part` is needed. The corpus part
  `29-engrave-plate` carries a model generated in code, its V-grooves as stairs of 0.01 mm.
- The UI's engrave editor has no fields for an engraving projected onto a 3D part
  (`kind.engrave.onto`, M5.14): applying keeps it, but the editor still asks for a bottom,
  which is then only the lowest the tip goes.
- The area an operation cuts (`op.region`, the 3D view's shading) is not shown for `engrave`:
  `strategy::area` returns `unsupported` for it, as for facing and the 3D operations.
- The oracle's exact check of a cone that gouges takes seconds a move (about a minute for the
  corpus plate's V-bit program cut 0.05 mm too deep, 2.3 s when it is right): a V-bit job with
  an error is slow to be told so.

**User guide** (M5.34; [docs/guide/](guide/README.md), architecture §9 "The user guide")

- Four workflow pages of M5.34 are not written: V-carving (M5.7, M5.8), chamfering (M5.5),
  PCB (M5.9) and engraved text (M5.4), whose operations exist (engraving a drawing's curves,
  M5.3, is a section of the 2D page). The guide's index says these are
  missing; each page drops its sentence there.
- The installing page names the released packages (the Windows setup, the `.deb`, the portable
  zips, `SHA256SUMS`; M5.29, M5.30) in a few lines each; not written: the download address,
  updating over an old version, and the AppImage and `.dmg` once they are released.
- The first-start steps for an unsigned build (Windows: "More info", "Run anyway"; macOS:
  "Open Anyway" under Privacy & Security) are written from the owner's wording and the
  platforms' documented behaviour; nobody has followed them with a PathCraft build on a clean
  Windows or macOS machine. The owner checks them with the first packages (the M5 exit
  criterion on release packaging).
- The nesting page saves `value.job` with `jq` and says `job.nest` writes nothing; `pathcraft-cli
  nest` with an output writes the nested job in one step.
- The guide has no pictures: the repository generates none of the app (rule 8 allows only
  images made in code). Pictures of the app drawn by a test through the headless UI harness
  would be the way, each with its `ATTRIBUTION.md` row.

**4th axis** (beyond the packages of M6 and M7; architecture §12.1)

- At an index position the strategies see the stock's bounding box, not what the other positions
  left: they cut air there, and `rest` reads nothing across positions. In-process material that
  turns with the part needs a model that is not a heightfield.
- The clearance cylinder has one radius, so a chuck wider than the stock lifts every link over
  it; a clearance surface of revolution (a radius along the axis) would not.
- A rotary setup of 2D operations needs `verify_part`: the derived part (D36, an oracle path)
  covers table setups, and wrapped ones from M7.7.
- Rotary dialects that take the shortest way or read the sign as a direction (`Shortest`,
  `Signed`), and controllers without inverse-time feed, which need the feed of a mixed linear
  and rotary move in their own convention: each waits for a controller that is verified.
- A machine's rotary joint direction comes from RS274's convention (−X for a part-side A,
  [gcode.md](gcode.md) §2 item 15) or from a check on the machine (M6.2), never from
  architecture §12.1's example of direction +X; a corpus machine defined from the example would
  cut every rotary part mirrored.
- A WCS origin off the rotary axis, a rotary axis on the tool side, and two rotary joints
  (3+2, "Later").
- M6's rotary judging has no achievable surface: inside corners a cutter cannot reach in an
  operation frame are reported as leftover warnings. A per-index achievable surface (a
  heightmap closing in each operation frame) is open.
- A thread mill on a rotary setup is refused (`unsupported`, M6.8): the oracle judges threads
  only in a table setup's thread region (M5.42–M5.48). Judging a thread milled at an index is
  open.
- M7.13's wrapped operation (architecture §12.1) plans with a round footprint and refuses a tool too large for the
  cylinder; offsetting by the true footprint on the unrolled plane would lift that limit.
- A wrapped operation's and rotary finishing's plans (`engine::turning`) are planned on every
  run, outside the session's plan cache, and what they cut is not in the in-process material of
  an operation after them, which cuts air there.
- After a `Simultaneous` block the joint stands at the unwrapped angle the block left it at; an
  indexed operation after it turns all the way back to its own angle, whole turns included.
- Engraved text (`geometry.text`) is not wrapped onto a cylinder; a drawing of it is.
- D177: a `Simultaneous` block whose feed is held at a joint's `max_feed` (or the machine's
  `max_cut`) can be refused at the post with `feed_limit`. Linking lowers the feed to the limit
  on the IR's move; the post's lines round their joint words, a short line's turn by a larger
  share (0.65 % measured) than the 0.5 % its F may take up. What keeps such a program below
  the limit (a headroom and its value, or lowering by what each written line needs) is the
  owner's to decide.
- The cycle time of feed moves that turn a rotary joint plans their corners in joint space with
  a degree counted as a millimetre (`engine::cycle_time`, "Rotary feeds"); it is compared with
  no machine yet.
- The default `safe_r` (D64, `job::rotary`) counts the tops of the rotary units' bodies but
  not those of the setup's machine-frame fixtures, so linking refuses a rapid into a tall
  machine-frame fixture instead of clearing it; counting them needs a job-crate change.
- M6.18: part 50, the square bar with pockets and holes on four faces, after #140 (on the
  tri-dexel stock a rapid retract beside a pocket's wall or out of a hole the size of the tool,
  and a re-entry tangent to a wall, are blocked as contact). Its generator is
  `corpus_rotary::featured_bar`, its job on the branch `M6.18-part-50-after-140`.
- M6.18: part 51's bosses narrower than the bar, after #140 (the retract from a clean-up pass
  beside such a boss is blocked as contact on the tri-dexel stock; the part has ribs across
  the whole bar until then).

**Code structure** (tech-debt review of `main` at #286, 2026-11-18)

The five changes that would most lower the cost of later work, smallest first; each ships on its
own, as a `chore:` pull request unless a package takes it. Effort is S, M or L. Read from the
code, not measured. The oracle's paths were not reviewed (D33).

1. **A native front-end crate beside `pathcraft-mcp`** (S). The desktop app and the CLI depend on
   the MCP server crate for what is not MCP: `host` (`read_capped`, `write_atomic`), `library`
   (the machine library, the configuration directory, the examples), `crash`, `invoke_guarded`
   and `reset_after_panic`. Change: these move to an L6 crate of their own, which `pathcraft-mcp`
   and both binaries use. Risk: low, a move without a change of behaviour; the layer table of
   architecture §2 gains a row.
2. **Shared strategy helpers, then one height resolution** (S, then M). `crates/strategy` holds
   `seg_dist` in eight identical copies (`dropcutter`, `outline`, `pocket`, `zlevel`,
   `zlevel/material`, `material/heightfield`, `material/section`, `slope`) and `num` in six;
   `MAX_LEVELS` is declared in six modules and re-exported by two. The step-down default, its checks and the
   level count are written out in facing, profile, pocket, adaptive, waterline and zlevel, each
   with its own error wording; the allowance check is pasted into the three 3D modules. The
   `Strategy` trait is implemented by four kinds, bypassed by four and used as a bound by none.
   Change, in two steps: the segment helpers go to `geom` (a `Shared change:` pull request); then
   one `strategy::heights` resolves top, bottom, step, levels and allowances, and every kind
   plans the same way. Risk: low. The helpers are identical code, so every golden stays byte for
   byte; unified heights change the wording of some errors. The copies in the oracle and the
   reference stay their own (D33, D36).
3. **A typed command contract for the UI** (M, one command at a time). About 50 output types of
   the engine derive `Serialize` only and its params `Deserialize` only, so the UI builds params
   with `json!` (about 140 places outside its tests) and reads results by string key (about 460)
   or with decoders written by hand (`Scene::from_value`, `SimData::from_value`). A renamed field
   compiles and fails at run time. The escaping of a JSON pointer's tokens is written three times
   (`job::error`, `engine::edit`, `ui-egui`'s `form`). Change: both derives on the engine's
   types, and a `Shell::run::<C: Command>` that still goes through `Registry::invoke`, so the
   single path of architecture §9 and the command log stay; the UI takes the pointer helpers
   from the engine. The job document can stay a `Value`. Risk: low to medium. The hand-written
   decoders also cap sizes (`MAX_TRIANGLES`, `MAX_LINES`); the caps must stay as checks after
   decoding.
4. **Out-of-date states from the engine's keys** (S to M). The engine knows exactly what a run
   and a plan depend on (`engine::reuse`, `engine::plan_cache`). The UI decides the same question
   again by comparing JSON, in two functions that nearly repeat each other
   (`workspace::same_inputs`, `status_bar::same_setup`), so the two statements can drift apart.
   Export stays safe either way: `job.run` decides by the engine's key. Change: a read-only
   command reports, per setup and operation, whether the session's run is current; the UI drops
   its own comparison. Risk: low to medium. The command is new output (additive), and a lookup
   reads and hashes every part file, so the UI asks on a refresh, never per frame. Beside it:
   `Session::parts` is written by `part.import`, read by nothing but tests and has no bound,
   while `parts_cache` holds the imports that commands use; `reuse` and `plan_cache` each define
   the same length-prefixed `field` for their keys.
5. **What each operation kind reads, said once** (M). The facts are stated three times: in
   `job::validate`, in each strategy's own checks (`dropcutter::plan` refuses `top` and
   `step_down` as the validator does) and as string matches in the UI (`is_planar`, `solid`,
   `walls` and `levels` in `editors/fields.rs`, `KINDS_3D` in `ribbon.rs`, `labels.rs`). The
   format's defaults are split: stepovers in `job`, the step down in `strategy`, and copies in
   the UI that a test pins. Adaptive (M4.11) is named in eleven places of the UI's code, in six
   files; every operation of M5 (V-carving, engraving) pays the same again. Change:
   methods on `OpKind` in `pathcraft-job`, beside `needs_solid`, `takes_cutter` and `head` and
   like them an exhaustive match (geometry class, which height and linking fields apply, the
   defaults), read by the validator and the strategies; the UI reads them through a read-only
   command, over the typed contract of change 3, which is why this one comes last. A table of
   descriptors as data is not proposed: a kind added to the enum must fail to compile until
   every fact about it is stated. Risk: medium. It is a shared change to `job` that must leave
   the schema as it is (D27); the reference keeps its own reading (D36).

Seen and left out of the five:

- `engine::pipeline::generate` is one function of about 500 lines that keys and looks up the
  plan cache, builds each operation's context, links, limits feeds and assembles the IR, the
  axis mode per block included (M6.12).
- `ui-egui`'s `form.rs` (about 2 700 lines) holds the field model, the form's state, the JSON
  patch and merge code and the drawing of every field kind in one file.
- `impl Shell` is spread over 31 files that share 35 fields; changes 3 and 5 shrink what each of
  them touches.
- The tests define their own in-memory hosts (ten `impl Host`, most of them in tests, examples
  and the harness) and box STL builders in several crates.

## Later (not scheduled)

- grblHAL dialect (D88): from its documentation, arcs on only as a sign-off confirms them, M6
  only where the machine definition says so; its reader profile in the oracle first. Until then
  GRBL 1.1 output is its nearest fit.
- Mach3 and Mach4 dialects (D88): from their manuals, the incremental I/J mode set explicitly,
  G61, G43 where the machine definition has a tool table; they need Windows and a licence.
- Quick selection for an operation's geometry (all, outer, inner contours, by kind or size; the
  owner, 2026-11-04): hard to get right, so the owner's feedback on a proposal comes before any
  implementation.
- 3+2 indexed 5-axis (two-joint `ik`, holder collision); then simultaneous 5-axis (research
  first).
- Machine sender (post-1.0 at the earliest): a separate crate, not reachable from MCP, with its own
  safety review and owner decision (architecture §1).
- Browser build (wasm UI via eframe web).
- PCB isolation milling (the owner, 2026-12-07): Gerber (RS-274X/X2, from Ucamco's public
  specification) and Excellon drill import, isolation passes around the copper for an engraving
  V-bit's or end mill's width at the cut depth, drilling, the board outline cut with tabs, and
  alignment holes for two-sided boards. Copper left unisolated is a warning with its location.
  Height maps from probing need the machine and stay with the sender. A design note and the
  owner's placement in a milestone come first; pcb2gcode or FlatCAM Evo serve as black-box
  comparisons under D85.
