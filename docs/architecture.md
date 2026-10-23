# pathcraft architecture

Status: **proposal, Phase 1.** Everything here is open to owner review. Items marked
**[OWNER]** need a decision in [decisions.md](decisions.md). Items marked **[ORACLE]** belong
to the owner and cannot change without the owner's approval (see AGENTS.md rule 1 and the oracle
section below).

---

## 1. Goals and non-goals

| Goal | How the architecture serves it |
|---|---|
| Safe, verified G-code | An independent oracle replays the *emitted text* and must pass every program before it is written out (§8). |
| One feature surface for UI, CLI and MCP | Every capability is a registry command called by id (§9). |
| Reviewable, layered code | Layered crates, checked by `cargo xtask layers` (§2). |
| Reproducible output | Deterministic pipeline: same job + same version gives byte-identical G-code (§10). |
| Browser build stays possible | L0–L5 and the oracle compile to `wasm32-unknown-unknown` (§11). |
| Growth to 4/5-axis | A tool-axis vector on every IR move, kinematics as data, a stock-model trait, and holder geometry in the tool model (§12). None of this is built in v1. |

Non-goals for v1: multi-axis machining, lathe, a machine sender (**[OWNER] D8**), scripting
inside posts, and cloud features.

---

## 2. Crate map and layers

```
L6  pathcraft-ui      pathcraft-cli      pathcraft-mcp          (binaries / front ends)
      \                   |                   /
L5                  pathcraft-engine                            (registry, commands, session, pipeline)
                   /      |        \            \
L4   pathcraft-post   pathcraft-gcode    ┊   pathcraft-oracle   (oracle: side column, allow-list)
          |                              ┊     uses ONLY: geom, mesh, tool, gcode
L3   pathcraft-linking                   ┊
          |                              ┊
L2   pathcraft-strategy  (one module per operation)
          |
L1   pathcraft-job   pathcraft-ir   pathcraft-import
          |
L0   pathcraft-geom   pathcraft-mesh   pathcraft-tool
```

| Layer | Crate | Contents | May depend on |
|---|---|---|---|
| L0 | `pathcraft-geom` | `Vec2/Vec3` (f64, mm), `Pose`, transforms, polylines with arcs (bulge), polygons with holes, offsetting (wrapper over the chosen offset crate), robust predicates, `libm` wrapper for deterministic trig | external only |
| L0 | `pathcraft-mesh` | Indexed triangle mesh, STL read/write (binary and ASCII, from bytes), BVH, Z-slicing, upper-envelope height field | geom |
| L0 | `pathcraft-tool` | Cutter shapes (flat, ball, bull, V-bit, drill, chamfer, engraver), holder stack, tool data types; *data plus profile function* | geom |
| L1 | `pathcraft-job` | Pure serde job model: parts, stock, setups, WCS, machine definition, tool library, operations (§3, §5) | L0 |
| L1 | `pathcraft-ir` | Machine-neutral toolpath IR (§4) | L0 |
| L1 | `pathcraft-import` | DXF, SVG and STEP to geom/mesh; tessellation. Takes `&[u8]`, never touches the file system | L0 |
| L2 | `pathcraft-strategy` | `facing`, `profile`, `pocket`, `drill`, `adaptive`, `dropcutter`, `waterline`, `zlevel`, … each in its own module behind a common `Strategy` trait | L0, L1 |
| L3 | `pathcraft-linking` | Leads, ramps, helices, retract policy, ordering (TSP), keep-down links | L0–L2 |
| L4 | `pathcraft-post` | Post processors: IR to text, driven by dialect data (§6) | L0–L3 |
| L4 | `pathcraft-gcode` | G-code lexer, parser and modal interpreter producing canonical motions (§7) | **L0 only** |
| L4½ | `pathcraft-oracle` (in `oracle/`) | Simulator, verifier, analytic checks (§8) | **geom, mesh, tool, gcode only** |
| L5 | `pathcraft-engine` | Command registry, session and undo, pipeline (strategy, linking, post, oracle), diagnostics | everything below |
| L6 | `pathcraft-cli`, `pathcraft-mcp`, `pathcraft-ui` | Front ends. No CAM logic; they parse input and call commands | engine (and L0 types for display) |
| — | `xtask` | `layers`, `verify-corpus`, `golden`, `wasm-check`, `floors` | anything (dev only) |

Notes on how this refines the proposed layers:

* **The IR is L1, not part of L2 or L4.** Strategies and posts both depend on it, so it has to
  sit below both.
* **Imports are L1.** STL lives in `mesh` (L0) because the oracle needs to read parts.
  DXF, SVG and STEP are heavier, carry more dependency risk, and the oracle never needs them, so
  they go in `import`.
* **The G-code parser is "L4 by placement, L0 by dependency".** `xtask layers` checks it against
  an explicit allow-list (`geom` only). It does **not** depend on `post`. Writer and reader
  sharing no code is deliberate: a formatting bug in the post cannot be hidden by a matching
  parsing bug.
* **The oracle is a side column.** It ranks above `gcode` and below `engine`, with a hard
  allow-list of `{geom, mesh, tool, gcode}`. The engine depends on the oracle so that every
  generated program is verified before it is returned.
* **Common-mode risk with `tool`.** The oracle uses only the *data types* from `pathcraft-tool`.
  It re-derives the cutter's lower-envelope profile with its own small function
  (`oracle::profile`), so a bug in `tool::Cutter::profile` cannot hide itself. `xtask layers`
  also forbids the oracle from calling methods named in a deny-list (`profile`, `offset`, …) via
  a simple source grep. The check is crude, but it is easy to review.

### `cargo xtask layers`

* Reads `cargo metadata`. Each workspace crate declares
  `[package.metadata.pathcraft] layer = N` (and `allow = [...]` for the oracle and gcode).
* Fails if any normal or build dependency points to a crate of equal or higher layer, or
  outside an allow-list.
* Also fails if an L0–L5 or oracle crate depends on a crate on the "native-only" list (`tokio`,
  `wgpu`, `rfd`, `serialport`, …). See §11.

### Workspace layout

```
crates/{geom,mesh,tool,job,ir,import,strategy,linking,post,gcode,engine,cli,mcp,ui}/
oracle/                 # pathcraft-oracle crate + tolerances.json   [ORACLE]
corpus/<part>/          # reference parts + expect.json              (floors only rise)
tests/golden/<case>/    # job.json, expected.nc, expected.verify.json
machines/               # machine definition data (*.json)
xtask/
docs/  plan/  log/
```

---

## 3. Job model (`pathcraft-job`, L1)

This crate holds pure data: `serde` + `schemars` derives and no behaviour beyond validation.
It is stored as JSON (`*.pcjob.json`) **[OWNER] D9**. Internally every length is **millimetres**
and every angle is **degrees** in files (radians in code). Display units are a UI preference only.

```text
Job
├─ schema: "pathcraft.job/1"                  # versioned; migrations are explicit commands
├─ meta: { name, notes }                      # no timestamps, no user names (determinism)
├─ machine: MachineRef { id } | Machine        # §5; inline copy is allowed for portability
├─ tools: [Tool]                              # the job's tool library (copied from user library)
├─ parts: [Part { id, source: { path, sha256, format }, transform: Affine3, units_in_file }]
└─ setups: [Setup]
     ├─ id, name
     ├─ stock: Box{min,max} | Cylinder{..} | FromPart{offset} | FromMesh{source}
     │         + material: Aluminium|Plastic{kind}|Wood{kind}|Pcb|Other(String)
     ├─ wcs: { register: G54..G59, origin: StockCorner{..}|StockTopCenter|PartPoint{..}|Explicit(Vec3),
     │         orientation: Rot3 }            # +Z only in v1; Rot3 is the 3+2 seam
     ├─ fixtures: [KeepOut { shape, name }]   # clamps/vise jaws; links and rapids must avoid
     ├─ heights: { clearance_z, safe_z }      # setup defaults
     └─ operations: [Operation]
          ├─ id (stable, user-visible, e.g. "op-3"), name, enabled
          ├─ tool: ToolId
          ├─ kind: tagged enum { Facing{..} | Profile{..} | Pocket{..} | Drill{..} | ... }
          ├─ geometry: GeometrySel { part, faces|edges|curves|regions|all }
          ├─ feeds: { rpm, cut, plunge, ramp, lead } (mm/min)
          ├─ heights: { top, bottom, step_down, allowance_xy, allowance_z } (overrides)
          └─ linking: { entry: Plunge|Ramp{angle}|Helix{r,angle}, lead_in, lead_out, retract: Full|Minimum|KeepDown }
```

Rules:

* Unknown fields are an error (`#[serde(deny_unknown_fields)]`), which follows from golden rule 2.
* Every parameter has a documented default in its schema. Defaults are part of the file-format
  version, so changing one is a format change.
* `Operation.kind` is a closed, tagged enum. A new strategy adds a variant and a module, and
  touches nothing else.
* Part geometry is referenced by path + sha256. A mismatched hash is a warning when reading and
  an error when running a job, unless `--accept-changed-parts` is given.

### Tool (`pathcraft-tool`, L0)

```text
Tool { id, number: u32 (T word), name,
       cutter: Flat{d} | Ball{d} | Bull{d, corner_r} | VBit{d, angle, tip_d} | Drill{d, point_angle}
             | Chamfer{d, angle, tip_d} | Engraver{d, angle, tip_d},
       flute_length, shank_d, stickout, flutes, center_cutting: bool,
       holder: [HolderSection { z0, z1, d0, d1 }],       # collision seam, unused in v1 checks except clearance
       presets: [FeedPreset { material, rpm, cut, plunge, step_down, step_over }] }
```

`Cutter::profile(r) -> Option<z>` gives the height of the cutter's lower envelope above the tip at
radial distance `r`. Every strategy and the simulator reason with this one function (the oracle
re-implements its own copy).

---

## 4. Toolpath IR (`pathcraft-ir`, L1)

The IR is machine-neutral. Coordinates are in the **setup's WCS**, in mm. The IR has no units
switch, no dialect and no line numbers.

```text
Program { setup: SetupId, blocks: [Block] }
Block   { source: OpRef { op_id, region: Option<u32> }, items: [Item] }
Item =
  | ToolChange { tool: ToolId, number: u32 }
  | Spindle    { rpm: f64, dir: Cw | Ccw | Off }
  | Coolant    { flood: bool, mist: bool }
  | Dwell      { seconds: f64 }
  | Move(Move)
  | Cycle(DrillCycle)          # high level; post emits G81/G83 or expands to G0/G1
  | Pause { reason }           # optional stop / manual tool change
  | Comment(String)            # ASCII-sanitised by the post

Move {
  kind:  Rapid | Feed { f: f64, class: Cut | Plunge | Ramp | LeadIn | LeadOut | Link },
  shape: Line | Arc { center: Vec3, normal: UnitVec3, ccw: bool, turns: u32 },   # helix = arc with Δ along normal
  to:    Pose { p: Vec3, axis: UnitVec3 },       # tool-axis vector, ALWAYS +Z in v1
}

DrillCycle { holes: [Vec3], r_plane: f64, depth: f64, peck: Option<f64>, dwell: Option<f64>, retract: ToR | ToInitial }
```

Invariants (checked by `ir::validate`, which runs in debug and in the pipeline):

1. The first `Move` is preceded by a `ToolChange` and a `Spindle` (unless the tool is a drag tool).
2. `axis == +Z` in v1. A post given any other axis returns `Error::UnsupportedToolAxis`; it is
   never silently dropped.
3. Arcs: `|to − center| ≈ |from − center|` within 1e-6 mm after projection onto the arc plane.
   `normal` is ±Z for G17. Any other normal makes the post linearise it, or reject it.
4. All numbers are finite. Feeds are > 0.
5. `class` is informational (preview colours, feed overrides, statistics). It never changes
   the motion.

The IR carries the *start* pose implicitly (the previous `to`). The program starts at
`Pose { p: (NaN-free) setup.clearance, axis: +Z }`, which is defined in the setup.

---

## 5. Machine definition format (data, `machines/*.json`)

```json
{
  "schema": "pathcraft.machine/1",
  "id": "generic-grbl-300x300",
  "name": "Generic GRBL router 300×300",
  "kinematics": { "type": "cartesian_xyz" },
  "axes": [
    { "name": "X", "kind": "linear", "min": 0,    "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "name": "Y", "kind": "linear", "min": 0,    "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "name": "Z", "kind": "linear", "min": -80,  "max": 0,   "max_feed": 1000, "max_accel": 200 }
  ],
  "feeds": { "max_cut": 4000, "max_plunge": 800, "rapid_estimate": 5000 },
  "spindle": { "control": "pwm", "min_rpm": 8000, "max_rpm": 24000, "directions": ["cw"], "spinup_s": 3.0 },
  "tool_change": { "type": "manual", "procedure": "split_files" },
  "controller": { "dialect": "grbl-1.1", "overrides": {} },
  "wcs_hint": { "G54": [150, 150, -40] }
}
```

* `kinematics.type` is an enum: `cartesian_xyz` (v1). Reserved for later: `xyz_a_rotary { axis_parallel: X, center }`,
  `xyz_ac_trunnion { .. }`, `xyz_bc_head { .. }`. A strategy or post that meets a kinematics it
  cannot handle returns an error.
* `axes[*].kind`: `linear` | `rotary` (rotary is reserved: parsed, then rejected by v1 posts).
* `tool_change.procedure`: `m6` | `m6_then_probe` | `pause_m0` | `split_files`. GRBL 1.1 ignores or
  rejects M6 depending on version, so the default for GRBL is `split_files` (one file per tool).
  See the dialect notes in [research.md](../plan/research.md).
* `wcs_hint` is optional. When present, the oracle checks the machine envelope in absolute
  machine coordinates. When absent, it checks only the *span* of the program against the axis
  travel and says so in the report.
* The machine library ships as data in `machines/`. Users add their own without recompiling.

---

## 6. Post-processor design (`pathcraft-post`, L4)

* **A single generic RS-274 writer** is configured by a `Dialect` table (data, versioned in the
  crate). Each controller is one `Dialect` value plus, when needed, a small Rust `hook` for
  behaviour that cannot be expressed as data (e.g. GRBL tool-change splitting). No user
  scripting in v1: it would be a determinism and safety hazard.

```text
Dialect {
  id: "grbl-1.1" | "grblhal" | "linuxcnc" | ...,
  units: Mm | Inch,                         # program units; IR is always mm
  decimals: { mm: 3, inch: 4, feed: 0, rpm: 0 },
  arcs: { ijk: true, r: false, planes: [G17], max_radius, min_radius, linearize_tol: 0.002 },
  canned_cycles: { g81, g82, g83, g73 } -> bool,     # false ⇒ expand to G0/G1 (default: false everywhere; opt-in per machine)
  comments: Paren | Semicolon | None,  max_line_len: Option<usize>,
  line_numbers: Off | Every(n),  program_delims: Option<'%'>,
  preamble: [Word],   postamble: [Word],             # see below
  tool_change: M6 | M6Probe | PauseM0 | SplitFiles,
  supports: { g43: bool, g64: Option<f64>, g91_1: bool, unit_words: bool, m7: bool, m8: bool, g53: bool },
  # never emitted by any dialect: G28, G28.1, G30, G92, G10, G41/G42, R-format arcs, N numbers
  # (semantics diverge across controllers; see research §4 hazard summary)
}
```

* **Mandatory preamble** (golden rule 1). The writer *always* emits, in this order, before any
  motion: units (`G21`/`G20`), plane `G17`, absolute `G90`, arc mode `G91.1` where the dialect
  supports it, feed-per-minute `G94`, cancel comp `G40`, cancel canned `G80`, cancel TLO `G49`
  where supported, WCS select (`G54`…). A post cannot turn these off. The oracle independently
  checks that units, plane and distance mode are set explicitly before the first motion.
* **Postamble**: spindle off, coolant off, retract to safe Z with `G0` in the WCS (never `G28` by
  default), `M30` (or `M2`).
* **Number formatting**: a single function `fmt_fixed(x, decimals)` built on Rust's `core::fmt`,
  which formats exactly and the same on every platform. Negative zero becomes `0`.
  Trailing zeros are trimmed per dialect.
* **Exactness after rounding**: the post re-checks each arc *after* rounding the endpoints and
  centre to output precision. If the radius mismatch exceeds the dialect's documented arc
  tolerance, it re-derives the centre, or splits or linearises the arc. The result must still
  pass the oracle.
* **Linearisation** (arcs not in G17, helices on controllers that lack them): chord error ≤
  `linearize_tol` (default 0.002 mm), always biased *outwards* from the part (safe side).
  Biasing outwards keeps chords from cutting into convex walls.
* **Errors, never omissions**: unsupported tool axis, rotary axis, inch output on a dialect
  without G20, or a feed above machine limits all return `PostError` with the op id and IR
  index.

---

## 7. G-code parser (`pathcraft-gcode`, L4, depends on geom only)

The parser reads arbitrary text. That covers pathcraft's own output, hand edits, and files from
other CAM programs (for `verify`).

* Lexer: words `[A-Z][+-]?number`, comments `( … )` and `; …`, optional `N` numbers, `%`
  delimiters, block delete `/`, case-insensitive. Rejects: NaN or garbage numbers, duplicate words
  in a block (except G/M across different modal groups), and two words of the same modal group in
  one block. These follow RS274NGC (Kramer, Proctor, Messina, NIST IR 6556, 2000).
* Interpreter: a modal state machine over RS274NGC modal groups (motion, plane, distance, arc
  distance, feed mode, units, cutter comp, TLO, WCS, stopping, spindle, coolant). Its output is a
  stream of **canonical events** in absolute WCS millimetres:
  `Rapid{from,to}`, `Linear{from,to,f}`, `Arc{from,to,center,normal,ccw,turns,f}`,
  `Dwell`, `Spindle{rpm,dir}`, `ToolChange{t}`, `Coolant`, `Stop`, `End`, each with source line
  and column.
* Canned cycles G81/G82/G83/G73 are expanded into canonical rapids and feeds, so the simulator
  sees exactly what the controller will do (R plane, G98/G99).
* **Unsupported means an error, not a skip**: G41/G42 (pathcraft never emits them and the oracle
  does not model them), G68 rotation, G51 scaling, macros, `O` subroutines, and parameters `#`
  are rejected with a location. The oracle cannot verify what it cannot interpret.
* The dialect is a parser option, because some semantics differ (e.g. GRBL's arc radius tolerance,
  or whether M6 is an error). The default is strict RS274NGC.

---

## 8. Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

The oracle judges programs. It never generates them. Its design priorities, in order: **independent,
simple, correct, then fast.**

### 8.1 Inputs

```text
verify(gcode_text, VerifyInput {
    part: Mesh (in WCS),           stock: StockShape (in WCS),
    tools: BTreeMap<u32, tool::Cutter>,    # by T number
    limits: Limits { axes: [min,max,max_feed], max_cut_feed, rpm: [min,max], wcs_origin: Option<Vec3> },
    expect: Expectations { allowance_xy, allowance_z, scallop_max, safe_z, rapid_policy, ignore_regions: [] },
    resolution: Resolution { cell: 0.05 mm, ... },   # from tolerances.json
}) -> Report
```

The oracle has no `Job` type. The engine (or the CLI `verify` command) converts job data into these
plain inputs. Because the oracle cannot see `Job`, it cannot share its bugs.

### 8.2 Pipeline

1. **Parse and interpret** with `pathcraft-gcode`. Any parse error fails the program.
2. **Static checks** over canonical events (no geometry):
   * The preamble sets units, plane and distance mode explicitly before the first motion.
   * `F` is set before the first feed move. Per-axis feed component `|Δxᵢ|/|Δx|·F ≤ axis.max_feed`.
     `F ≤ max_cut_feed`.
   * `S` is within `[min_rpm, max_rpm]` whenever the spindle is on. No feed move into stock with
     the spindle off (checked in step 3).
   * Every `T` used has a tool definition.
   * Envelope: every endpoint, and the extreme points of every arc (axis-aligned bbox of the arc),
     lies within the axis travel. This is absolute if `wcs_origin` is known, otherwise a span check
     plus a warning.
3. **Simulation** through the `StockModel` trait:

```rust
pub trait StockModel {
    fn from_stock(shape: &StockShape, res: &Resolution) -> Self;
    /// Remove the volume swept by `cutter` moving along `seg`; report contact.
    fn sweep(&mut self, cutter: &CutterShape, seg: &Segment) -> Contact; // Contact { removed_volume, max_depth, cells }
    fn height_at(&self, x: f64, y: f64) -> Option<f64>; // 3-axis models only
}
```

   v1 implements **`Heightmap`**, a regular XY grid over the stock bbox plus the largest tool
   radius. It stores one `f32` top-of-material per cell, sampled at the **cell centre**. Later models
   (`TriDexel`, `Voxel`) implement the same trait for 4/5-axis.

   Sweep algorithm, deliberately simple and **exact at cell centres**:
   * Arcs and helices are first split into chords with sagitta `≤ cell/20`, with z interpolated.
     The chord error `ε_arc` is added to the check tolerances.
   * For a line move from `a` to `b`, and for every cell `q` in the move's xy bbox grown by R:
     `h[q] = min(h[q], min_{t∈[0,1]} z(t) + profile(ρ_q(t)))`, where `ρ_q(t) = |q − xy(t)|`
     (only where `ρ ≤ R`). Every supported profile is convex and nondecreasing in ρ, and `ρ_q` is convex in t,
     so this is a **1-D convex minimisation** with a single minimum. Flat cutters: closed form
     (clip the segment to the disc around `q`, take the lower endpoint z). All others: golden-section
     search to 1e-7 mm. No per-sample "stamping". Stamping leaves artificial scallops, and its error
     analysis is harder to review.
   * A second, independent implementation (dense stamping at spacing `cell/8`) is kept *in tests
     only*. It must agree with the exact sweep within its own stated bound on random moves.
   * Record removal per move, plus the line that last lowered each cell (for blame).
   * **Rapids** (G0) are checked conservatively, because some controllers move axes
     independently ("dog-leg") rather than in a straight line. The tool is swept over the
     axis-aligned box spanned by start and end, at the *lower* of the two Z values. Any removal is
     `rapid_contact`.
   * A **feed move that removes material with the spindle off** is an error.
   * **Shank/holder**: the shank (above flute length) is swept like a flat cutter of the shank
     radius at `z_tip + flute_length`. Any removal is `shank_contact`.
   * Fixtures (`KeepOut`) are a second heightmap of obstacles. Any tool, shank or holder contact
     with them is `fixture_contact`.
   * Cost is O(moves × bbox cells × search iterations). That is slow, and obviously correct.

   **Known blind spot** (stated in every report): a defect is missed only if it contains no cell
   centre. Maximum undetectable gouge depth: ball `≈ c²/(4R)` (0.0004 mm at c = 0.05 mm, R = 1.5);
   V-bit of half-angle β: `c/(√2·tan β)` (**0.061 mm** for β = 30° at c = 0.05). V-bit and engraver
   tools therefore get a finer grid (§8.3).

4. **Comparison with the part**:
   * `part_h[q]`: the part's upper envelope at cell centre `q` (the max z of all triangles covering `q`,
     found by rasterising each triangle over the cells in its bbox). Cells outside the part get
     `−∞` (stock should be fully removed there, down to the setup's floor if any).
   * **Achievable surface** `ach[q]`: the best a 3-axis cutter can do. This is the morphological
     *opening* of `part_h` by each finishing tool's profile, taking the minimum over tools:
     `drop[p] = max_q (part_h[q] − profile(|q−p|))`, then `ach[q] = min_p (drop[p] + profile(|q−p|))`.
     These are brute-force loops over neighbouring cells. This is how the oracle tells
     "the tool physically cannot reach" from "the strategy missed it" without trusting the
     strategy's warnings.
   * **Gouge**: `stock_h[q] < part_h[q] − tol.gouge`. The report gives location, depth, and the
     line of the move that caused it (the simulator records the last move that lowered each cell).
   * **Unexpected leftover**: `stock_h[q] > max(part_h[q] + allowance_z, ach[q]) + scallop_max + tol.leftover`
     and `q` not inside a declared `ignore_region`. A declared region is still *reported* (as info),
     and the corpus tracks its area, so a strategy cannot quietly excuse itself.
5. **Report** (JSON, deterministic): pass/fail, counts and the worst instances of every check,
   coverage `%` (cells within tolerance of target), removed volume, max gouge, max leftover,
   simulator resolution and sampling error bounds, runtime (informational, excluded from golden
   comparisons).

### 8.3 Proposed tolerances (`oracle/tolerances.json`) **[ORACLE] [OWNER] D6**

| Quantity | Proposed value | Rationale |
|---|---|---|
| Heightmap cell size | **0.05 mm** (corpus and default verify) | Below desktop-mill repeatability (~0.02–0.05 mm), so the simulation is not the weakest link. Memory: 100×100 mm stock → 4 M cells × 4 B = 16 MB; 300×300 mm → 36 M cells = 144 MB. |
| Cell-count cap | 64 M cells; above this, cell becomes 0.1 then 0.2 mm, *and the report says so* | Keeps verify usable for full-bed jobs. The coarsening is deterministic. |
| Cell size for V-bit / engraver moves | **0.01 mm**, on tiles covering only the engraving region | Brings the V-bit blind depth to ≈ 0.012 mm at β = 30°, close to `tol.gouge`. |
| Sweep accuracy | exact per cell (golden section to 1e-7 mm) | No sampling error term. |
| Arc chordal error in sim | ≤ cell / 20 (0.0025 mm), added to check tolerances | The chord lies inside the arc. |
| `tol.gouge` | **0.01 mm** | Gouges are the worst failure. At the corpus cell size this is the strictest value that still clears f32 noise and post rounding (0.001 mm). |
| `tol.leftover` | **0.02 mm** above target (`target = part + allowance`, or the achievable surface) | Looser than gouge. Leftover material is a quality issue, not a safety one. |
| `scallop_max` | from the operation (declared), default 0.01 mm for finishing | Scallops are expected. Their declared height is checked against the analytic formula. |
| `tol.rapid_contact` | **0** removed cells (any contact is an error) | Rapids must never touch stock. |
| Rapid clearance | XY rapids at `z ≥ safe_z`. Vertical G0 descents must stop ≥ **1.0 mm** above the simulated stock under the full tool footprint | "Rapid below safe Z" is an error, not a warning. A keep-down rapid policy is a later, opt-in mode (`rapid_policy = clearance(2.0 mm)`). |
| Feed limits | exact (relative tolerance 1e-9 after unit conversion) | Hard machine limits. |
| RPM limits | exact | Same. |
| Envelope | exact (0 mm margin), tool tip position | Holder or stick-out envelope comes later with holder geometry. |
| Post arc rounding | radius mismatch ≤ **0.001 mm** after rounding; IJK only, never R-format; ≤ 180° per block | Beats the strictest *documented* controller limit (NIST RS274NGC / Mach3: 0.002 mm). GRBL's limit is not documented. See research §4. |
| Analytic: volume | `|V_sim − V_true| ≤ √2·P·cell·d` (P = boundary length, d = depth) and ≤ 1 % | Derived from boundary-cell count. Typical observed error is far smaller. |
| Analytic: scallop | `h_true − m·cell/2 − 1e-4 ≤ h_meas ≤ h_true + 1e-4` (`m` = surface slope at cusp) | A cusp between samples is under-measured by at most slope × half cell. |
| Analytic: hole position | centroid of removed cells within **0.25 × cell** of nominal | Digitised-disk centroid error is a small fraction of a cell. |

Rationale for "slow and simple": with a 6 mm tool at 0.05 mm, a 1 mm move touches ~3 k cells
(≈ 30 golden-section iterations each for non-flat tools). A 10 m toolpath is therefore ~10⁹–10¹⁰
operations, which is minutes per op single-threaded. The oracle may use `rayon` over *independent* work only
(different moves cannot be parallelised because they conflict on cells; different *checks* and
different *corpus cases* can). A faster path, such as exact per-cell segment minima, can be
added later as a second implementation that must agree with the simple one.

### 8.4 Analytic tests (known answers)

* **Pocket volume**: rectangular, circular and island pockets with a flat end mill. Compare with
  the closed-form volume (area minus corner fillets of radius R, times depth).
* **Ball-end scallop** on a flat floor: `h = R − √(R² − (s/2)²)`. Stepover is chosen as a multiple
  of the cell so cusps land on sample points.
* **Scallop on a slope** θ: effective stepover `s/cos θ` for raster passes perpendicular to the slope.
* **Hole positions**: drill a grid. Hole centres come from removed-cell centroids and from
  the canonical event positions.
* **Facing flatness**: max-min of `stock_h` over the faced area must be 0 (flat tool, same Z).
* **Injected faults** (the M0 exit criteria): one feed move pushed 0.5 mm into a wall must give a
  gouge at the right line; one G0 moved through stock must give a rapid-contact error at the right line;
  a missing `G21` must fail; F above the limit must fail.

### 8.5 Reference corpus (`corpus/`)

Each part directory holds `part.stl` (and `part.step`/`part.dxf` when relevant), `expect.json`
(applicable operations and their parameters, and **floors**: min coverage %, max leftover area,
max runtime ×), and `README.md` (what it tests). Planned set: open pocket, pocket with 2 islands,
slot narrower than the tool (must warn: unreachable), thin wall 0.8 mm, hole grid (5 diameters),
chamfered block, hemisphere R25, engraved text (single-line font), stepped bosses, PCB isolation
board (later).

`cargo xtask verify-corpus` runs every part × every applicable op through
engine → post → oracle and writes `target/corpus/report.json`. It fails if:
any gouge, rapid, limit or envelope error; any metric worse than its floor; or any floor in the diff
lower than on `main` (floors only rise; checked against `git show main:corpus/...`).

---

## 9. Command registry (`pathcraft-engine`, L5)

```rust
pub trait Command: Send + Sync {
    const ID: &'static str;                 // "job.run", "gcode.verify", ...
    type Params: DeserializeOwned + JsonSchema;
    type Output: Serialize + JsonSchema;
    fn docs() -> CommandDocs;               // summary, markdown body, side effects, examples
    fn run(ctx: &mut Ctx, p: Self::Params) -> Result<Output<Self::Output>, CommandError>;
}
pub struct Output<T> { pub value: T, pub diagnostics: Vec<Diagnostic> }   // warnings never vanish
pub struct Diagnostic { severity, code: &'static str, message, location: Option<Location> }
pub enum Location { Param(JsonPointer), Op(OpId), Point(Vec3), Region(Polygon), GcodeLine(u32) }
```

* The `Registry` erases types to `invoke(id, serde_json::Value) -> Result<Value, CommandError>`.
  **UI, CLI and MCP all go through `invoke`.** The UI's typed helper `ctx.call::<C>(params)`
  serialises and dispatches by id, so no hidden fast path exists. A test asserts that every
  CLI subcommand and MCP tool maps to a registry id, and that every id is reachable from both.
* **Examples are tests.** `docs().examples` (params + expected output or expected error code)
  run in `cargo test -p pathcraft-engine`. The schema is produced by `schemars` and snapshot-tested.
* `Ctx` holds a `Session` (open documents by handle, undo stack as a list of applied
  commands) and a `Host` trait for I/O (`read(path) -> bytes`, `write(path, bytes)`), provided by
  the front end. This keeps the engine free of `std::fs` (§11). MCP gets undo for free.
* Initial ids (M0 in bold): **`command.list`**, **`command.describe`**, **`job.validate`**,
  **`job.run`** (generate + post + verify), **`gcode.verify`**, **`sim.render_png`**, **`part.import`**,
  `job.new`, `job.open`, `job.save`, `op.add`, `op.update`, `op.remove`, `tool.add`,
  `setup.set_stock`, `toolpath.generate`, `post.export`, `machine.list`, `post.list`.
* Versioning: ids are stable. Breaking param changes bump `Command::VERSION` and keep the old one
  available for a release.
* MCP: each command becomes one MCP tool (`.` → `_`), with the JSON schema as `inputSchema`, and docs
  as `description`. PNG outputs are returned as MCP image content. File access is confined to
  workspace roots passed at startup. The MCP server has no capability to talk to a machine.
  Implementation: `rmcp` (official SDK, Apache-2.0/MIT, features `server` + `transport-io` only;
  its `auth` feature pulls C code). The SDK sits behind a thin adapter, so a hand-rolled stdio JSON-RPC
  loop can replace it if rmcp's fast release cadence becomes a burden.

---

## 10. Determinism

Requirement: the same job + same pathcraft version gives **byte-identical G-code**. The target is
the same bytes on every supported platform (Linux, macOS, Windows, wasm). CI enforces it.

| Source of nondeterminism | Rule |
|---|---|
| Hash-map iteration | No `HashMap`/`HashSet` iteration in anything that influences output. Use `BTreeMap`/`IndexMap`. Enforced by a clippy `disallowed-types` list in L1–L5, with an allow-attribute and comment where only lookup is used. |
| Parallelism | `rayon` only as `par_iter().map(pure).collect()` (order-preserving). No parallel float reductions. `xtask golden` runs each case with `RAYON_NUM_THREADS=1` and `=8` and compares bytes. |
| Transcendentals | `sin/cos/atan2/sqrt…`: `sqrt` is IEEE-exact. Everything else goes through the `libm` crate (pure Rust), wrapped in `geom::m`, never `f64::sin`. Platform libm results differ in the last ulp. `disallowed-methods` enforces this. |
| FMA / fast-math | Rust never fuses implicitly. `mul_add` is banned outside `geom::m`. |
| Float formatting | `core::fmt` (exact, platform independent) via `post::fmt_fixed`. |
| Time, randomness, environment | No timestamps, user names, hostnames or paths in output. Optional header metadata comes only from the job. Any RNG is seeded from the job. |
| IDs | Op ids and region ids are deterministic (sequential, or derived from the input). No UUIDv4. |
| Inputs | Part files are hashed. Import is deterministic (stable triangle order). |

Golden tests (`tests/golden/<case>/`) store `job.json`, `expected.nc`, `expected.verify.json`.
`cargo xtask golden --bless` rewrites them, and the diff is reviewed in the PR. CI runs goldens on
three OSes plus `wasm32-wasip1` (via wasmtime).

---

## 11. The wasm boundary

* **Must compile to `wasm32-unknown-unknown`**: geom, mesh, tool, job, ir, import, strategy,
  linking, post, gcode, oracle, engine. CI job: `cargo xtask wasm-check`.
* Rules for those crates: no `std::fs`, `std::net`, `std::process`, `std::thread::spawn`, or
  `std::time::Instant` (wall time for reports goes through `Host::now()`). No C/C++ build
  dependencies (no `cc`, no `bindgen`), and no `getrandom`. `rayon` sits behind the default-on
  `parallel` feature, which is off for wasm.
* I/O is bytes in and bytes out (`&[u8]` importers, `Host` trait in engine).
* Native-only crates: `tokio` (if MCP uses it), `wgpu`/`eframe` (ui; eframe does have a web
  backend, but the browser build is a later decision), `rfd`, `clap`, and `serialport` if a
  sender ever lands.

---

## 12. Seams for 4th / 5th axis (designed, not built)

| Seam | v1 state | Later |
|---|---|---|
| IR `Pose.axis` | always +Z, validated | 3+2 indexed: constant per block. Simultaneous: varies per move |
| `Setup.wcs.orientation: Rot3` | identity only | 3+2 setups; 4th-axis indexed faces |
| Machine `kinematics` enum | `cartesian_xyz` | `xyz_a_rotary`, trunnion/head types. Inverse kinematics lives in post |
| Post `Dialect` axes | XYZ | A/B/C words, TCP mode (G43.4 / TCPC dialects) |
| `StockModel` trait | `Heightmap` | `TriDexel` (Van Hook-style) for 4/5-axis |
| Tool holder geometry | stored, used for clearance warnings only | holder and shank collision checks in oracle |
| `Strategy` trait takes `ToolAxisPolicy` | only `Fixed(+Z)` accepted | `Indexed(dir)`, `Tilted{lead,tilt}` |

---

## 13. Error handling and safety mechanics

* Workspace lints: `clippy::unwrap_used`, `expect_used`, `panic`, `indexing_slicing` (in oracle and
  gcode), `todo`, `unimplemented` = **deny** in non-test code. `#![forbid(unsafe_code)]` in every crate.
* Errors are typed per crate (`thiserror`). The engine maps them to `CommandError { code, message, location }`.
* Strategies return `Result<(Toolpath, Vec<Diagnostic>), StrategyError>`. Unreachable regions are
  `Diagnostic::warning("unreachable", Location::Region(..))`.
* The pipeline cannot write a program that failed verification. `job.run` returns the report and
  an error, and leaves the output file unwritten. `--unsafe-skip-verify` does not exist.
