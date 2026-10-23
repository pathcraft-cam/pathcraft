# pathcraft roadmap

Exit criteria are measurable: corpus metrics, tests and gates, not impressions. "Gates green" means
the full "before you finish" checklist in [AGENTS.md](../AGENTS.md) passes in CI on Linux,
macOS and Windows, plus the wasm check.

Estimates are **agent-hours** (one capable coding agent working with tool access, including test
writing and review fixes). They are planning numbers with roughly ±50 % uncertainty. Parallel
agents shorten calendar time but not total hours.

Coverage below means the share of target cells within tolerance of the target surface (part +
allowance, or the achievable surface). The oracle computes it (architecture §8).

---

## M0 — Walking skeleton + oracle (≈ 70 h)

Scope: cargo workspace, xtask (`layers`, `verify-corpus`, `golden`, `wasm-check`), clippy and deny
config, CI; command registry and JSON job file; STL import; flat end mill; **facing** operation;
**GRBL 1.1 post**; G-code parser; heightmap simulator; verifier; CLI (`run`, `verify`, `render`);
minimal stdio MCP server exposing the same commands; first 5 reference parts; golden tests.

| Work package | h |
|---|---|
| Workspace, lints, xtask layers, CI, cargo-deny, ATTRIBUTION | 8 |
| geom/mesh/tool minimal (Vec3, STL binary and ASCII, bbox, flat cutter) | 6 |
| job + ir + machine JSON, schemas | 6 |
| facing strategy + simple linking (retract to safe Z) | 6 |
| GRBL post + fmt_fixed + preamble | 4 |
| gcode lexer, parser, modal interpreter | 8 |
| oracle: heightmap, sweep, static checks, comparison, achievable surface, report | 14 |
| engine registry, commands, Host, diagnostics | 6 |
| CLI + PNG render (`png` crate, hillshade) | 4 |
| MCP stdio server | 4 |
| corpus (5 parts) + goldens + injected-fault tests | 4 |

Exit criteria:
- [ ] `pathcraft run corpus/01-block/job.json -o out.nc` and the same call via MCP `job_run` produce byte-identical output, and both include a passing verify report.
- [ ] Injected faults are caught at the correct source line: (a) a feed move 0.5 mm into a wall gives `gouge`; (b) a G0 through stock gives `rapid_contact`; (c) a missing G21 gives `preamble`; (d) F above `max_cut` gives `feed_limit`. Each is a test.
- [ ] Analytic: facing flatness 0.000 mm; faced-volume error within the §8.3 bound on 3 stock sizes.
- [ ] 5 corpus parts × facing: 0 errors; coverage of the faced region = 100 %.
- [ ] Determinism: goldens are identical on Linux, macOS, Windows and wasm32-wasip1, with 1 and 8 threads.
- [ ] `cargo xtask layers` rejects a deliberately bad dependency (test fixture).
- [ ] All L0–L5 + oracle crates build for wasm32-unknown-unknown.

## M1 — 2.5D core (≈ 140 h)

Scope: profile (inside/outside, climb/conventional, tabs), offset pocketing with islands, zigzag
clearing, drilling (G81/G82/G83 + expansion where unsupported), ramp/helix/plunge entry, lead-in
and lead-out arcs, ordering (nearest-neighbour + 2-opt), DXF and SVG import, arcs in output,
LinuxCNC and grblHAL posts, corner-rest warnings (unreachable regions), corpus grows to 15 parts.

Exit criteria:
- [ ] Corpus (15 parts) × applicable ops: 0 gouge, rapid, limit or envelope errors.
- [ ] Pocket and profile coverage ≥ 99.5 % against the achievable surface. Every remaining region > 0.1 mm² is reported as an `unreachable` warning with location.
- [ ] Analytic pocket volumes (rectangle, circle, 2 islands) within the bound; hole-centre error ≤ 0.25 cell on the 5-diameter hole grid.
- [ ] "Slot narrower than tool" yields an `unreachable` warning and no toolpath into it.
- [ ] Ordering: total rapid length on the hole-grid part ≤ 1.10 × the best known tour (computed offline by brute force or Concorde, stored in expect.json).
- [ ] Output passes the GRBL arc-radius check after rounding (0 arc errors in a parser run in grbl mode).

## M2 — Desktop UI v1 (≈ 120 h)

Scope: egui/wgpu app. Job tree (setups → ops), part and stock view, toolpath preview coloured by
move class, simulation playback from the oracle heightmap, verify report panel with click-to-locate,
tool library editor, machine picker. Every action goes through a registry command.

Exit criteria:
- [ ] A scripted UI test (egui_kittest or headless harness) builds the M1 pocket job from scratch. Its G-code is byte-identical to the CLI result.
- [ ] Test: every UI action maps to a registry id; no command is UI-only.
- [ ] 1 M-segment toolpath preview at ≥ 30 fps on the CI reference GPU (software renderer: ≥ 10 fps).
- [ ] Undo/redo round-trips for all M1 ops (property test: random edit sequences, then undo all, returns the original job byte-for-byte).

## M3 — 3D finishing and roughing (≈ 160 h)

Scope: STEP import (per decision D20), ball and bull-nose cutters, drop-cutter
raster/parallel finishing, waterline, Z-level roughing with allowance, hemisphere and freeform corpus
parts.

Exit criteria:
- [ ] Hemisphere R25, ball R3, stepover 1.0 mm: measured scallop within the §8.3 analytic band; coverage ≥ 99 % within scallop_max + tol.
- [ ] Drop-cutter vs oracle opening: max |CL-z − opening-z| ≤ 0.005 mm over 10⁴ random points on 5 meshes (flat, ball, bull).
- [ ] Z-level roughing leaves allowance 0.3 ± 0.05 mm on all corpus 3D parts; 0 gouges.
- [ ] Waterline on hemisphere: loop radii match analytic values ±0.005 mm at 10 Z levels.
- [ ] STEP import succeeds on ≥ 18/20 corpus STEP files (AP203/AP214 from 3 different CAD exporters).

## M4 — Adaptive clearing and rest machining (≈ 150 h)

Scope: engagement-controlled clearing, Stage A (engagement limiting) per decision D21; Stage B only after a freedom-to-operate review. 2.5D first, then on Z-level layers, 2D and 3D rest
machining from the simulated stock, cycle-time estimator with acceleration limits.

Exit criteria:
- [ ] Oracle-measured radial engagement never exceeds target + 5° on corpus pockets (the engagement metric is added to the oracle with owner approval).
- [ ] Adaptive vs offset pocketing on corpus: estimated cycle time ≤ 0.9× at equal max chip load, 0 gouges.
- [ ] Rest machining after a 6 mm rough with a 2 mm tool: coverage ≥ 99.5 % and removed volume = the analytic remaining volume ±2 %.
- [ ] Cycle-time estimate within ±10 % of the times measured on two real machines (owner-provided logs).

## M5 — v1.0 release (≈ 100 h)

Scope: all v1 controllers from decision D3 with goldens; machine library (≥ 8 popular desktop
machines); engraving (single-line font, V-carve basic); PCB stock workflow per D4; docs site;
installers for Windows, macOS and Linux; MCP tool docs and an agent tutorial.

Exit criteria:
- [ ] Every corpus part × every applicable op × every v1 dialect: 0 errors; the floors in `corpus/` are all at or above M4 values.
- [ ] Each v1 dialect's output is accepted by the real controller or its official simulator, *in the owner's lab* (owner signs off; ≥ 3 test parts cut per dialect family).
- [ ] Fuzzing: 24 h `cargo fuzz` on the gcode parser and importers with no panics (corpus checked in).
- [ ] Clean `cargo deny`, complete ATTRIBUTION.md, reproducible release builds (two builders, same hash).

## Later (not scheduled)

- 4th axis: indexed (3+1), then wrapped rotary. Needs a tri-dexel stock model in the oracle.
- 3+2 indexed 5-axis; then simultaneous 5-axis (research only).
- Machine sender (if D8 = later): separate L6 crate with its own safety review.
- Browser build (wasm UI via eframe web).
