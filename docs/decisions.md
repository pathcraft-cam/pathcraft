# Owner decisions

Each entry has a recommendation, the alternatives, and the consequences of each. Status is
**OPEN** until the owner answers. Then the answer and date are recorded, and the entry becomes
binding for all agents.

## Summary

IDs are stable identifiers, not an order: D20 and D21 sit next to the decisions they refine.
**Blocks** names the earliest milestone that cannot start until the decision is answered. Agents
must not start work in a blocked milestone (see [AGENTS.md](../AGENTS.md), "Picking work").

| ID | Decision | Blocks | Status |
|---|---|---|---|
| [D1](#d1--project-name) | Project name | first crates.io publish or public release | OPEN |
| [D2](#d2--default-units) | Default units | M0 | OPEN |
| [D3](#d3--controller-list-for-v1) | Controller list for v1 | M1 | OPEN |
| [D4](#d4--input-formats-for-v1) | Input formats for v1 | M1 | OPEN |
| [D20](#d20--step-import-strategy) | STEP import strategy | M3 | OPEN |
| [D21](#d21--adaptive-constant-engagement-clearing-and-patents) | Adaptive (constant-engagement) clearing and patents | M4 | OPEN |
| [D5](#d5--ui-style) | UI style | M2 | OPEN |
| [D6](#d6--oracle-tolerances-and-simulator-resolution) | Oracle tolerances and simulator resolution | M0 | OPEN |
| [D7](#d7--telemetry) | Telemetry | M2 | OPEN |
| [D8](#d8--machine-sender-in-v1) | Machine sender in v1? | M5 | OPEN |
| [D9](#d9--file-formats-for-job-and-machine-data) | File formats for job and machine data | M0 | OPEN |
| [D10](#d10--contribution-policy) | Contribution policy | M0 | OPEN |
| [D11](#d11--cutter-compensation-in-controller-g41g42) | Cutter compensation in controller (G41/G42) | M0 | OPEN |
| [D12](#d12--arc-output-default) | Arc output default | M1 | OPEN |
| [D13](#d13--tool-change-on-grbl-family-controllers) | Tool change on GRBL-family controllers | M0 | OPEN |
| [D14](#d14--determinism-scope) | Determinism scope | M0 | OPEN |
| [D15](#d15--oracle-ownership-mechanics) | Oracle ownership mechanics | M0 | OPEN |
| [D16](#d16--rapid-policy-default) | Rapid policy default | M0 | OPEN |
| [D17](#d17--platforms-and-msrv) | Platforms and MSRV | M0 | OPEN |
| [D18](#d18--ci-and-hosting) | CI and hosting | M0 | OPEN |
| [D19](#d19--mcp-server-scope) | MCP server scope | M0 | OPEN |
| [D22](#d22--multi-axis-scope-and-order) | Multi-axis scope and order | M6 | OPEN |

---

### D1 — Project name
- **Recommendation:** keep **pathcraft**. The crate name `pathcraft` (and `pathcraft-*`) is free on crates.io
  (checked 2026-10-22). A web search found no CAM product of that name; the nearest is *PathCAM*
  (xenovacivus, GitHub, a small 2.5D tool).
- Alternatives: a more distinctive coined name, to reduce confusion with PathCAM and with FreeCAD's
  former "Path" workbench.
- Consequences: renaming later is cheap until the first crates.io publish and first release, and
  expensive after. **Action for owner:** a USPTO/EUIPO/DPMA trademark search (I did not do one).
  Then reserve the crates.io names and GitHub org.
- Blocks: first crates.io publish or public release (M5 at the latest)
- Status: OPEN

### D2 — Default units
- **Recommendation:** internal and file units are **millimetres** (always). UI display defaults to mm,
  with a per-user inch preference. Posts can emit G20 inch programs per machine.
- Alternatives: (b) per-job units stored in the job; (c) inch default.
- Consequences: (a) gives one code path and no conversion bugs inside the engine. Conversion happens
  only at UI and post boundaries, and the oracle checks inch output by parsing it back. (b) doubles
  test surface.
- Blocks: M0 (job model, post, oracle units)
- Status: OPEN

### D3 — Controller list for v1
- **Recommendation:** these five dialect profiles:
  1. **GRBL 1.1**: the largest installed base. Unsupported words fail loudly (error 20), which suits a safe-subset post.
  2. **grblHAL**: the GRBL profile plus feature flags for canned cycles, tool table and M6.
  3. **LinuxCNC**: the reference RS274NGC semantics. Full public docs. Also the parser's yardstick.
  4. **Mach3/Mach4**: one profile with a version switch; G91.1 is mandatory. It approximately covers PlanetCNC.
  5. **FluidNC**: a GRBL alias marked *beta*. Its wiki could not be reached during research, so its behaviour is not yet verified.

  Defer to v1.x, each as a small data profile once someone tests on hardware: UCCNC (no unit
  words), Centroid Acorn (`;` comments, inch default, no G91.1), MASSO (no G43/G91.1), and
  Carbide Motion (ignores WCS and G43). Do not target Marlin or Smoothieware: G0 = G1, and their
  G28/G61 semantics are incompatible.
- Alternatives: GRBL + LinuxCNC only (smaller test matrix); add UCCNC/Centroid in v1 (wider
  reach, needs hardware access).
- Consequences: every v1 dialect needs owner hardware sign-off (M5 exit criterion). Do you have
  access to GRBL, grblHAL, LinuxCNC and Mach machines, or to their simulators?
- Blocks: M1 (M0 builds only the GRBL 1.1 post)
- Status: OPEN

### D4 — Input formats for v1
- **Recommendation:** STL (M0), DXF and SVG (M1), STEP AP203/AP214 (M3, see the risk note below).
  Gerber/Excellon for PCB in v1.x after M5, not v1.0.
- Alternatives: add OBJ/3MF (cheap, mesh only); include Gerber in v1.0 (PCB workflow sooner, at
  the cost of ~40 h); drop STEP from v1 (removes the largest dependency risk).
- Consequences: STEP is the most-requested format and the riskiest. No pure-Rust STEP reader is
  production-grade today. On the independent step-conformance benchmark, released `truck` reads 21/28
  shop parts and master reads 23/28. Open issues include silently dropped edges (with an `Ok`
  return), Fusion 360 files that fail, and NaN panics. Every C++/OCCT-based binding is LGPL (opencascade-rs) or
  has a confused license (ogeom), so all of them are rejected. See D20.
- Blocks: M1 (M0 imports only STL)
- Status: OPEN

### D20 — STEP import strategy
- **Recommendation:** M3 ships STEP via `truck-stepio` **pinned to a git revision**, behind a
  `step` feature. It runs inside a validation wrapper: `catch_unwind` at the import boundary
  (the only allowed use, documented), plus a face-count, bbox and watertightness check after
  tessellation. Any failure is a clear error that suggests STL export. We upstream fixes to truck.
  Exit criterion M3: ≥ 18/20 corpus STEP files.
- Alternatives: (b) write our own AP203/AP214 reader for the planar, cylindrical, conical,
  toroidal and B-spline subset that desktop parts use (~150–250 h, full control); (c) STL/3MF only
  for v1 and ask users to export meshes; (d) contribute to and depend on `step-io` (new, MIT/Apache, immature).
- Consequences: (a) is fastest, but quality is capped by truck. (b) is a large project of its own.
  (c) removes risk and is honest, but is a weaker product.
- Blocks: M3
- Status: OPEN

### D21 — Adaptive (constant-engagement) clearing and patents
- **Recommendation:** M4 builds **Stage A** first. That is offset pocketing with engagement limiting
  (corner loops, local trochoids, feed modulation), drawn only from academic literature (Choy & Chan
  2003, Ibaraki et al. 2010, Bae et al. 2003, Pateloup et al. 2004). **Stage B**, true
  constant-engagement clearing, waits for the owner to commission a **freedom-to-operate review**.
  Known patent families include US 8,295,972 "High performance milling" (Celeritive/VoluMill,
  issued 2012-10-23, priority 2008; expiry needs checking, roughly 2028–2029) and related
  "non-concentric milling" patents.
- Alternatives: build Stage B now, from academic sources only, and accept the risk; or skip adaptive
  entirely in v1.
- Consequences: Stage A gets most of the tool-life benefit on desktop machines. Stage B is the
  marketing feature. A permissively licensed project cannot shield its users from third-party
  patent claims. Apache-2.0's patent grant covers only contributors' own patents, and the MIT
  option has no explicit patent grant.
- Blocks: M4
- Status: OPEN

### D5 — UI style
- **Recommendation:** a **familiar workflow, original design**. The model is Setup → Operations
  tree, tool library, simulate/verify, because users coming from Fusion/Carbide Create will know it. The visual
  design, layout and naming are our own, and the UI copies no proprietary UI assets or layouts
  pixel-for-pixel. Distinctive features: a verify panel always visible, and every UI action shown as
  its command (copyable for CLI/MCP).
- Alternatives: (b) a close Fusion clone (fast to learn; trade-dress risk, inherits its
  complexity); (c) a novel model such as a feature-recognition-first or node-graph UI (differentiating, slower to
  build, unfamiliar).
- Blocks: M2
- Status: OPEN

### D6 — Oracle tolerances and simulator resolution
- **Recommendation:** the table in [architecture.md §8.3](architecture.md#83-proposed-tolerances-oracletolerancesjson-oracle-owner-d6).
  In short: cell 0.05 mm (cap 64 M cells, deterministic coarsening to 0.1 / 0.2 mm, reported);
  gouge 0.01 mm; leftover 0.02 mm; rapids touching stock = 0 cells; XY rapids only at ≥ safe Z;
  vertical G0 descents stop ≥ 1.0 mm above stock; feeds, RPM and envelope exact; post arc radius
  mismatch ≤ 0.002 mm.
- Alternatives: looser (cell 0.1 mm, gouge 0.02 mm): 4× faster and less memory, but misses
  small gouges. Tighter (cell 0.02 mm): 6× memory, minutes per op.
- Consequences: these are owner-owned. Agents may never change them.
- Blocks: M0 (`oracle/tolerances.json`, package M0.7)
- Status: OPEN

### D7 — Telemetry
- **Recommendation:** **none**. No network calls at all from the app, CLI or MCP server. Crash
  reports are written locally and the user may attach them to an issue themselves.
- Alternatives: opt-in anonymous usage stats; an opt-in update check.
- Consequences: no usage data for prioritisation. That gap is covered by corpus and issue
  tracker. An update check can be revisited later as a separate opt-in decision.
- Blocks: M2 (the first front end that could make network calls beyond CLI/MCP)
- Status: OPEN

### D8 — Machine sender in v1?
- **Recommendation:** **export files only in v1.** A sender (serial/telnet streaming, jog, probe,
  hold/resume) is a separate safety domain: real-time behaviour, error recovery, and machines moving
  under software control. Plan it post-1.0 as a separate L6 crate with its own review. Users already
  have mature senders (UGS, bCNC, CNCjs, Candle, gSender).
- Alternatives: a minimal "stream file" sender in v1 (~40 h plus hardware testing).
- Consequences: no one-click cutting. On the other hand, the MCP server can never move a machine in v1, which is a
  safety property worth stating publicly.
- Blocks: M5 (v1 scope)
- Status: OPEN

### D9 — File formats for job and machine data
- **Recommendation:** JSON for job, machine, tool library and corpus expectations, with published JSON
  Schemas. One parser, the same format MCP uses, and generated docs.
- Alternatives: TOML for hand-edited machine and tool files (nicer to edit, but two formats).
- Blocks: M0 (job, machine and corpus files)
- Status: OPEN

### D10 — Contribution policy
- **Recommendation:** MIT OR Apache-2.0 inbound = outbound with a **DCO** (`Signed-off-by`), no CLA.
  AI-agent commits carry a `Co-Authored-By` trailer. The human submitter signs off.
- Alternatives: a CLA (allows relicensing later; deters contributors).
- Blocks: M0 (first contributions; DCO check in CI, package M0.1)
- Status: OPEN

### D11 — Cutter compensation in controller (G41/G42)
- **Recommendation:** **never emit in v1.** All offsets are computed in CAM, and the oracle rejects
  G41/G42 in input. Controller comp makes the emitted path differ from the actual path, and
  dialects implement it differently.
- Alternatives: optional "wear comp" output for LinuxCNC users who tune on the machine.
- Blocks: M0 (parser and oracle reject G41/G42)
- Status: OPEN

### D12 — Arc output default
- **Recommendation:** emit G2/G3 in the G17 plane (IJK incremental, G91.1 where supported).
  Linearise arcs in other planes and helices on dialects without them, with chords biased outward.
  Per-machine option: "linearise all" for controllers with poor arc handling.
- Blocks: M1 (M0 facing emits lines only)
- Status: OPEN

### D13 — Tool change on GRBL-family controllers
- **Recommendation:** for GRBL 1.1, the default is **split files** (one file per tool, each with a full
  preamble). grblHAL/FluidNC/LinuxCNC use M6 per the machine definition. Also selectable:
  `pause_m0` (M5, retract, M0 with a comment, then the user changes the tool and re-zeros).
- Consequences: split files are the safest default (no reliance on controller M6 semantics), but
  the user has to re-zero Z per tool. That is documented in the setup sheet.
- Blocks: M0 (GRBL 1.1 post, package M0.5)
- Status: OPEN

### D14 — Determinism scope
- **Recommendation:** byte-identical across **all supported platforms** (Linux, macOS, Windows,
  wasm) for the same version. This requires `libm` for all transcendentals and CI on all four.
- Alternatives: same-platform only. That is simpler and allows platform libm, but cross-platform golden
  diffs make CI flaky and bug reports harder.
- Blocks: M0 (CI matrix and golden exit criterion)
- Status: OPEN

### D15 — Oracle ownership mechanics
- **Recommendation:** `oracle/`, `crates/gcode/` (the oracle's eyes) and `corpus/**/expect.json`
  floors are listed in `CODEOWNERS` with the owner as the required reviewer. Branch protection
  on `main`. Agents propose oracle changes as issues with reproducers.
- Alternatives: `crates/gcode` stays freely editable (it is also used by `verify` on foreign files).
  Faster to change, but weakens oracle independence.
- Blocks: M0 (CODEOWNERS and branch protection, package M0.1)
- Status: OPEN

### D16 — Rapid policy default
- **Recommendation:** strict. Every XY rapid happens at ≥ safe Z (default stock top + 5 mm).
  Keep-tool-down linking uses *feed* moves inside the cleared region, which the oracle checks like
  any cut.
- Alternatives: allow clearance-based XY rapids (≥ 2 mm over simulated stock): shorter cycle times,
  a more complex oracle rule.
- Blocks: M0 (oracle rapid checks, package M0.7)
- Status: OPEN

### D17 — Platforms and MSRV
- **Recommendation:** Windows 10+, macOS 12+ (x86_64 and arm64), Linux x86_64/arm64 (X11 and Wayland).
  MSRV = stable minus 2 releases, edition 2024.
- Blocks: M0 (toolchain pin and CI matrix, package M0.1)
- Status: OPEN

### D18 — CI and hosting
- **Recommendation:** GitHub, with GitHub Actions on Linux, macOS and Windows plus a wasm job. Releases
  are built in CI.
- Alternatives: Codeberg/Forgejo (more community-aligned for an open hardware tool; weaker macOS
  CI).
- Blocks: M0 (CI, package M0.1)
- Status: OPEN

### D19 — MCP server scope
- **Recommendation:** stdio transport only in v1. It exposes every registry command, with file access
  confined to workspace roots given on the command line. No network transport and no machine
  control.
- Alternatives: add streamable-HTTP transport (remote agents; needs auth design).
- Blocks: M0 (MCP server, package M0.10)
- Status: OPEN

### D22 — Multi-axis scope and order
- **Recommendation:** pathcraft is a multi-axis CAM program. **v1.0 machines in 3 axes** and ships
  every multi-axis format and interface, checked by readiness tests in M0 (architecture §12). The
  4th axis comes directly after v1.0: M6 indexed (3+1), M7 wrapped and simultaneous 4-axis.
  5-axis (3+2, then simultaneous) comes after that.
- Alternatives: (b) pull indexed 4th axis into v1.0. M5 grows by ≈ 130 h, and v1.0 then needs the
  tri-dexel oracle and 4th-axis hardware sign-off. (c) Add the multi-axis fields only when M6
  starts. M0 is ≈ 6 h smaller, but job, machine and IR formats then change after a release and
  need migrations.
- Consequences: (a) keeps the v1.0 safety scope small, and M0's readiness tests keep the formats
  honest. The controller list (D3) matters for M6: GRBL 1.1 is believed to drive only X, Y and Z,
  so 4th-axis users would need grblHAL, FluidNC, LinuxCNC or Mach. That is unverified and is
  checked against controller documentation before M6 (research open items). M6 sign-off needs
  owner access to a 4th-axis machine or its controller's simulator. Do you have one?
- Blocks: M6
- Status: OPEN
