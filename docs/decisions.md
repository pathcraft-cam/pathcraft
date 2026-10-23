# Owner decisions

Each entry has a recommendation, the alternatives, and the consequences of each. Status is
**OPEN** until the owner answers. Then the answer and date are recorded, and the entry becomes
binding for all agents.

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
- Status: OPEN

### D2 — Default units
- **Recommendation:** internal and file units are **millimetres** (always). UI display defaults to mm,
  with a per-user inch preference. Posts can emit G20 inch programs per machine.
- Alternatives: (b) per-job units stored in the job; (c) inch default.
- Consequences: (a) gives one code path and no conversion bugs inside the engine. Conversion happens
  only at UI and post boundaries, and the oracle checks inch output by parsing it back. (b) doubles
  test surface.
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
  marketing feature. An Apache-2.0 project cannot shield its users from patent claims.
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
- Status: OPEN

### D7 — Telemetry
- **Recommendation:** **none**. No network calls at all from the app, CLI or MCP server. Crash
  reports are written locally and the user may attach them to an issue themselves.
- Alternatives: opt-in anonymous usage stats; an opt-in update check.
- Consequences: no usage data for prioritisation. That gap is covered by corpus and issue
  tracker. An update check can be revisited later as a separate opt-in decision.
- Status: OPEN

### D8 — Machine sender in v1?
- **Recommendation:** **export files only in v1.** A sender (serial/telnet streaming, jog, probe,
  hold/resume) is a separate safety domain: real-time behaviour, error recovery, and machines moving
  under software control. Plan it post-1.0 as a separate L6 crate with its own review. Users already
  have mature senders (UGS, bCNC, CNCjs, Candle, gSender).
- Alternatives: a minimal "stream file" sender in v1 (~40 h plus hardware testing).
- Consequences: no one-click cutting. On the other hand, the MCP server can never move a machine in v1, which is a
  safety property worth stating publicly.
- Status: OPEN

### D9 — File formats for job and machine data
- **Recommendation:** JSON for job, machine, tool library and corpus expectations, with published JSON
  Schemas. One parser, the same format MCP uses, and generated docs.
- Alternatives: TOML for hand-edited machine and tool files (nicer to edit, but two formats).
- Status: OPEN

### D10 — Contribution policy
- **Recommendation:** Apache-2.0 inbound = outbound with a **DCO** (`Signed-off-by`), no CLA.
  AI-agent commits carry a `Co-Authored-By` trailer. The human submitter signs off.
- Alternatives: a CLA (allows relicensing later; deters contributors).
- Status: OPEN

### D11 — Cutter compensation in controller (G41/G42)
- **Recommendation:** **never emit in v1.** All offsets are computed in CAM, and the oracle rejects
  G41/G42 in input. Controller comp makes the emitted path differ from the actual path, and
  dialects implement it differently.
- Alternatives: optional "wear comp" output for LinuxCNC users who tune on the machine.
- Status: OPEN

### D12 — Arc output default
- **Recommendation:** emit G2/G3 in the G17 plane (IJK incremental, G91.1 where supported).
  Linearise arcs in other planes and helices on dialects without them, with chords biased outward.
  Per-machine option: "linearise all" for controllers with poor arc handling.
- Status: OPEN

### D13 — Tool change on GRBL-family controllers
- **Recommendation:** for GRBL 1.1, the default is **split files** (one file per tool, each with a full
  preamble). grblHAL/FluidNC/LinuxCNC use M6 per the machine definition. Also selectable:
  `pause_m0` (M5, retract, M0 with a comment, then the user changes the tool and re-zeros).
- Consequences: split files are the safest default (no reliance on controller M6 semantics), but
  the user has to re-zero Z per tool. That is documented in the setup sheet.
- Status: OPEN

### D14 — Determinism scope
- **Recommendation:** byte-identical across **all supported platforms** (Linux, macOS, Windows,
  wasm) for the same version. This requires `libm` for all transcendentals and CI on all four.
- Alternatives: same-platform only. That is simpler and allows platform libm, but cross-platform golden
  diffs make CI flaky and bug reports harder.
- Status: OPEN

### D15 — Oracle ownership mechanics
- **Recommendation:** `oracle/`, `crates/gcode/` (the oracle's eyes) and `corpus/**/expect.json`
  floors are listed in `CODEOWNERS` with the owner as the required reviewer. Branch protection
  on `main`. Agents propose oracle changes as issues with reproducers.
- Alternatives: `crates/gcode` stays freely editable (it is also used by `verify` on foreign files).
  Faster to change, but weakens oracle independence.
- Status: OPEN

### D16 — Rapid policy default
- **Recommendation:** strict. Every XY rapid happens at ≥ safe Z (default stock top + 5 mm).
  Keep-tool-down linking uses *feed* moves inside the cleared region, which the oracle checks like
  any cut.
- Alternatives: allow clearance-based XY rapids (≥ 2 mm over simulated stock): shorter cycle times,
  a more complex oracle rule.
- Status: OPEN

### D17 — Platforms and MSRV
- **Recommendation:** Windows 10+, macOS 12+ (x86_64 and arm64), Linux x86_64/arm64 (X11 and Wayland).
  MSRV = stable minus 2 releases, edition 2024.
- Status: OPEN

### D18 — CI and hosting
- **Recommendation:** GitHub, with GitHub Actions on Linux, macOS and Windows plus a wasm job. Releases
  are built in CI.
- Alternatives: Codeberg/Forgejo (more community-aligned for an open hardware tool; weaker macOS
  CI).
- Status: OPEN

### D19 — MCP server scope
- **Recommendation:** stdio transport only in v1. It exposes every registry command, with file access
  confined to workspace roots given on the command line. No network transport and no machine
  control.
- Alternatives: add streamable-HTTP transport (remote agents; needs auth design).
- Status: OPEN
