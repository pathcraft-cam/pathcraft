# pathcraft architecture

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-23 · **Change:** major (front ends in
> `apps/`, never-crash mechanics, controller hazards and source keys moved in from the research notes)

Status: **proposal, Phase 1.** Everything here is open to owner review. Text marked
**(proposed, open: Dn)** is a recommendation waiting for an owner answer. It is not binding, and
work that depends on it is blocked (see AGENTS.md, "Owner questions"). Items marked **[ORACLE]**
belong to the owner and cannot change without the owner's approval (see AGENTS.md rule 1 and the
oracle section below).

---

## 1. Goals and non-goals

| Goal | How the architecture serves it |
|---|---|
| Safe, verified G-code | An independent oracle replays the *emitted text* and must pass every program before it is written out (§8). |
| One feature surface for UI, CLI and MCP | Every capability is a registry command called by id (§9). |
| Reviewable, layered code | Layered crates, checked by `cargo xtask layers` (§2). |
| Reproducible output | Deterministic pipeline: same job + same version gives byte-identical G-code (§10). |
| Browser build stays possible | L0–L5 and the oracle compile to `wasm32-unknown-unknown` (§11). |
| Universal multi-axis CAM | pathcraft aims at 3-, 4- and 5-axis milling. v1.0 machines in 3 axes, but the v1 formats and interfaces already have their multi-axis shape: workpiece-frame poses with a tool-axis vector in the IR, a tool-axis policy per operation, kinematic chains as machine data, a clearance surface instead of a safe Z, joint-space G-code events, and a pose-based stock model (§12). Anything a build cannot machine is rejected with an error, never approximated. |

Non-goals for v1.0: generating or verifying 4- and 5-axis toolpaths (M6 and later,
**(proposed, open: D22)**; the formats are ready for them, §12), lathe and mill-turn, a machine sender
(**proposed, open: D8**), scripting inside posts, and cloud features.

---

## 2. Crate map and layers

```
L7   pathcraft (desktop)     pathcraft-cli                  (binaries in apps/)
           |                       |          \
L6   pathcraft-ui-egui             |      pathcraft-mcp     (front-end libraries)
           \                       |          /
L5                  pathcraft-engine                            (registry, commands, session, pipeline)
                   /      |        \            \
L4   pathcraft-post   pathcraft-gcode    ┊   pathcraft-oracle   (oracle: side column, allow-list)
          |                              ┊     uses ONLY: geom, mesh, tool, kin, gcode
L3   pathcraft-linking                   ┊
          |                              ┊
L2   pathcraft-strategy  (one module per operation)
          |
L1   pathcraft-job   pathcraft-ir   pathcraft-import
          |
L0   pathcraft-geom   pathcraft-mesh   pathcraft-tool   pathcraft-kin
```

| Layer | Crate | Contents | May depend on |
|---|---|---|---|
| L0 | `pathcraft-geom` | `Vec2/Vec3` (f64, mm), `UnitVec3`, `Pose` (point + tool-axis vector), `Iso3` rigid transforms and rotations, polylines with arcs (bulge), polygons with holes, offsetting (wrapper over the chosen offset crate), robust predicates, `libm` wrapper for deterministic trig | external only |
| L0 | `pathcraft-mesh` | Indexed triangle mesh, STL read/write (binary and ASCII, from bytes), BVH, Z-slicing, upper-envelope height field | geom |
| L0 | `pathcraft-tool` | Cutter shapes (flat, ball, bull, V-bit, drill, chamfer, engraver), holder stack, tool data types; *data plus profile function* | geom |
| L0 | `pathcraft-kin` | Kinematic chains: linear and rotary joints, axis directions, pivots, limits. Forward and inverse kinematics, rotary unwrapping (§5.1) | geom |
| L1 | `pathcraft-job` | Pure serde job model: parts, stock, setups, WCS, machine definition, tool library, operations (§3, §5) | L0 |
| L1 | `pathcraft-ir` | Machine-neutral toolpath IR (§4) | L0 |
| L1 | `pathcraft-import` | DXF, SVG and STEP to geom/mesh; tessellation. Takes `&[u8]`, never touches the file system | L0 |
| L2 | `pathcraft-strategy` | `facing`, `profile`, `pocket`, `drill`, `adaptive`, `dropcutter`, `waterline`, `zlevel`, … each in its own module behind a common `Strategy` trait | L0, L1 |
| L3 | `pathcraft-linking` | Leads, ramps, helices, retract policy, ordering (TSP), keep-down links | L0–L2 |
| L4 | `pathcraft-post` | Post processors: IR to joint values (inverse kinematics) to text, driven by dialect data (§6) | L0–L3 |
| L4 | `pathcraft-gcode` | G-code lexer, parser and modal interpreter producing canonical motions (§7) | **L0 only** |
| L4½ | `pathcraft-oracle` (in `oracle/`) | Simulator, verifier, analytic checks (§8) | **geom, mesh, tool, kin, gcode only** |
| L5 | `pathcraft-engine` | Command registry, session and undo, pipeline (strategy, linking, post, oracle), diagnostics | everything below |
| L6 | `pathcraft-ui-egui` (`crates/ui-egui`), `pathcraft-mcp` (`crates/mcp`) | Front-end libraries: the egui shell and the MCP server. No CAM logic; they parse input and call commands. The UI crate is swappable | engine (and L0 types for display) |
| L7 | `pathcraft` (`apps/pathcraft`), `pathcraft-cli` (`apps/pathcraft-cli`) | Binaries: the desktop app, and the CLI (`run`, `verify`, `render`, and `mcp` for the stdio MCP server). They provide the `Host` (§9) and the last-resort panic guard (§13) | L6, engine |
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
  allow-list of `{geom, mesh, tool, kin, gcode}`. The engine depends on the oracle so that every
  generated program is verified before it is returned.
* **Common-mode risk with `tool`.** The oracle uses only the *data types* from `pathcraft-tool`.
  It re-derives the cutter's lower-envelope profile with its own small function
  (`oracle::profile`), so a bug in `tool::Cutter::profile` cannot hide itself. `xtask layers`
  also forbids the oracle from calling methods named in a deny-list (`profile`, `offset`, …) via
  a simple source grep. The check is crude, but it is easy to review.
* **Common-mode risk with `kin`.** Posts turn workpiece poses into joint values with `kin`'s
  inverse kinematics. The oracle goes the other way: it turns the *emitted* joint values back into
  poses with its own forward kinematics (`oracle::fk`), using only `kin`'s data types. An IK bug
  therefore shows up as a pose mismatch instead of hiding itself. The deny-list includes `kin`'s
  `fk`, `ik` and `unwrap`.

### `cargo xtask layers`

* Reads `cargo metadata`. Each workspace crate declares
  `[package.metadata.pathcraft] layer = N` (and `allow = [...]` for the oracle and gcode).
* Fails if any normal or build dependency points to a crate of equal or higher layer, or
  outside an allow-list.
* Also fails if an L0–L5 or oracle crate depends on a crate on the "native-only" list (`tokio`,
  `wgpu`, `rfd`, `serialport`, …). See §11. Nothing below L6 depends on egui, eframe, winit or rfd.
* `crates/` holds L0–L6; `apps/` holds the L7 binaries.

### Workspace layout

```
crates/{geom,mesh,tool,kin,job,ir,import,strategy,linking,post,gcode,engine,mcp,ui-egui}/
apps/pathcraft/         # desktop app (L7)
apps/pathcraft-cli/     # CLI, including `pathcraft-cli mcp` (L7)
oracle/                 # pathcraft-oracle crate + tolerances.json   [ORACLE]
corpus/<part>/          # reference parts + expect.json              (floors only rise)
tests/golden/<case>/    # job.json, expected.nc, expected.verify.json
machines/               # machine definition data (*.json)
xtask/
docs/                   # architecture, roadmap detail (one-page summary: ROADMAP.md)
plan/                   # gitignored: research and planning notes (AGENTS.md, "Local planning notes")
local/                  # gitignored: open owner questions (AGENTS.md, "Owner questions")
```

---

## 3. Job model (`pathcraft-job`, L1)

This crate holds pure data: `serde` + `schemars` derives and no behaviour beyond validation.
It is stored as JSON (`*.pcjob.json`) **(proposed, open: D9)**. Internally every length is **millimetres**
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
     ├─ stock: Box{min,max} | Cylinder{axis, center, radius, length} | FromPart{offset} | FromMesh{source}
     │         + material: Aluminium|Plastic{kind}|Wood{kind}|Pcb|Other(String)
     ├─ wcs: { register: G54..G59, origin: StockCorner{..}|StockTopCenter|PartPoint{..}|Explicit(Vec3),
     │         orientation: Rot3 }            # defines the workpiece frame (all rotary joints at 0)
     ├─ workholding: Table | Rotary { joint: JointId, pivot: Option<Vec3> }
     │                                        # Rotary: the part turns with that joint; pivot = measured
     │                                        # axis position, overriding the machine's nominal one
     ├─ fixtures: [KeepOut { shape, name, frame: Workpiece | Machine }]
     │                                        # clamps, vise jaws, chuck, tailstock; Workpiece-frame
     │                                        # fixtures turn with the part. Links and rapids must avoid all
     ├─ clearance: Plane { clearance_z, safe_z } | Cylinder { clearance_r, safe_r }
     │                                        # setup defaults; Cylinder is about the rotary axis
     └─ operations: [Operation]
          ├─ id (stable, user-visible, e.g. "op-3"), name, enabled
          ├─ tool: ToolId
          ├─ tool_axis: Fixed(UnitVec3) | Indexed { joints: {JointId: deg} } | Wrapped { joint }
          │             | Simultaneous { policy }  # default Fixed(+Z); see §12
          ├─ kind: tagged enum { Facing{..} | Profile{..} | Pocket{..} | Drill{..} | ... }
          ├─ geometry: GeometrySel { part, faces|edges|curves|regions|all }
          ├─ feeds: { rpm, cut, plunge, ramp, lead } (mm/min)
          ├─ heights: { top, bottom, step_down, allowance_xy, allowance_z } (overrides; measured
          │            along the tool axis, or radially for Wrapped)
          └─ linking: { entry: Plunge|Ramp{angle}|Helix{r,angle}, lead_in, lead_out, retract: Full|Minimum|KeepDown }
```

Rules:

* Unknown fields are an error (`#[serde(deny_unknown_fields)]`), which follows from golden rule 2.
* Every parameter has a documented default in its schema. Defaults are part of the file-format
  version, so changing one is a format change.
* **Multi-axis fields are part of schema 1.** `tool_axis`, `workholding`, `clearance`, fixture
  `frame` and rotary joints exist from the first file version, with defaults `Fixed(+Z)`,
  `Table`, `Plane` and `Workpiece`. A build that reads a value it cannot machine returns
  `unsupported_axis_mode` with the JSON pointer. 4-axis support then adds behaviour, not a
  file-format migration.
* `Operation.kind` is a closed, tagged enum. A new strategy adds a variant and a module, and
  touches nothing else.
* Part geometry is referenced by path + sha256. A mismatched hash is a warning when reading and
  an error when running a job, unless `--accept-changed-parts` is given.

### Tool (`pathcraft-tool`, L0)

```text
Tool { id, number: u32 (T word), name,
       cutter: Flat{d} | Ball{d} | Bull{d, corner_r} | VBit{d, angle, tip_d} | Drill{d, point_angle}
             | Chamfer{d, angle, tip_d} | Engraver{d, angle, tip_d},
       flute_length, shank_d, stickout, gauge_length, flutes, center_cutting: bool,
                                                         # gauge_length: spindle nose to tip; head-side
                                                         # rotary kinematics need it
       holder: [HolderSection { z0, z1, d0, d1 }],       # collision seam, unused in v1 checks except clearance
       presets: [FeedPreset { material, rpm, cut, plunge, step_down, step_over }] }
```

`Cutter::profile(r) -> Option<z>` gives the height of the cutter's lower envelope above the tip at
radial distance `r`. Every strategy and the simulator reason with this one function (the oracle
re-implements its own copy).

---

## 4. Toolpath IR (`pathcraft-ir`, L1)

The IR is machine-neutral. Coordinates are in the setup's **workpiece frame** (the WCS with every
rotary joint at 0), in mm. Every position is a `Pose`: the tool tip plus the tool-axis vector
(tip towards spindle). The IR never contains joint values; posts derive them with inverse
kinematics (§5.1, §6). In 3-axis work the workpiece frame and the WCS coincide and the axis is
+Z. The IR has no units switch, no dialect and no line numbers.

```text
Program { setup: SetupId, blocks: [Block] }
Block   { source: OpRef { op_id, region: Option<u32> }, axis_mode: Fixed | Indexed | Simultaneous,
          items: [Item] }
Item =
  | ToolChange { tool: ToolId, number: u32 }
  | Spindle    { rpm: f64, dir: Cw | Ccw | Off }
  | Coolant    { flood: bool, mist: bool }
  | Dwell      { seconds: f64 }
  | Move(Move)
  | Reorient { axis: UnitVec3, hint: [JointHint] }   # indexed rotation; starts and ends on the clearance surface
  | Cycle(DrillCycle)          # high level; post emits G81/G83 or expands to G0/G1
  | Pause { reason }           # optional stop / manual tool change
  | Comment(String)            # ASCII-sanitised by the post

Move {
  kind:  Rapid | Feed { f: f64, class: Cut | Plunge | Ramp | LeadIn | LeadOut | Link },
  shape: Line | Arc { center: Vec3, normal: UnitVec3, ccw: bool, turns: u32 },   # helix = arc with Δ along normal
  to:    Pose { p: Vec3, axis: UnitVec3, hint: [JointHint] },   # hint usually empty
}
JointHint { joint: JointId, deg: f64 }   # unwrapped rotary angle the strategy intends (winding
                                         # number on continuous axes, choice between IK solutions)

DrillCycle { holes: [Vec3], r_plane: f64, depth: f64, peck: Option<f64>, dwell: Option<f64>, retract: ToR | ToInitial }
```

* **Feed `f`** is the tool-tip speed relative to the workpiece, in mm/min, for every move. Posts
  convert it to what the controller needs: plain `F` for moves without rotary motion, inverse
  time (`G93`) or the dialect's rotary feed mode otherwise.
* **Interpolation.** A `Line` moves the tip on a straight line in the workpiece frame while the
  tool axis turns along the great circle from the start axis to `to.axis`. Controllers interpolate
  *joints* linearly, which is a different path once a rotary joint moves. The post subdivides such
  moves until the joint-linear path is within `linearize_tol` of the IR path, and the oracle
  checks the joint-linear path that was actually emitted (§8.2).

Invariants (checked by `ir::validate`, which runs in debug and in the pipeline):

1. The first `Move` is preceded by a `ToolChange` and a `Spindle` (unless the tool is a drag tool).
2. `axis_mode` constrains the axis: `Fixed` ⇒ the axis is constant in the block. `Indexed` ⇒ it
   changes only through `Reorient`. `Simultaneous` ⇒ it may change on any move.
   **v1 accepts only `Fixed` with `axis == +Z` and empty hints.** Anything else returns
   `unsupported_axis_mode` from `ir::validate` and from the post; it is never silently dropped
   or flattened.
3. Arcs: `|to − center| ≈ |from − center|` within 1e-6 mm after projection onto the arc plane.
   `normal` is ±`axis` (the arc lies in the plane normal to the tool axis). The post emits G17
   when inverse kinematics maps that plane to the machine XY plane; otherwise it linearises the
   arc, or rejects it.
4. All numbers are finite. Feeds are > 0.
5. `class` is informational (preview colours, feed overrides, statistics). It never changes
   the motion.

The IR carries the *start* pose implicitly (the previous `to`). The program starts at the
setup's start pose on its clearance surface, with axis +Z.

---

## 5. Machine definition format (data, `machines/*.json`)

```json
{
  "schema": "pathcraft.machine/1",
  "id": "generic-grbl-300x300",
  "name": "Generic GRBL router 300×300",
  "axes": [
    { "name": "X", "kind": "linear", "dir": [1, 0, 0], "min": 0,   "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "name": "Y", "kind": "linear", "dir": [0, 1, 0], "min": 0,   "max": 300, "max_feed": 5000, "max_accel": 500 },
    { "name": "Z", "kind": "linear", "dir": [0, 0, 1], "min": -80, "max": 0,   "max_feed": 1000, "max_accel": 200 }
  ],
  "kinematics": { "part_side": [], "tool_side": ["X", "Y", "Z"] },
  "feeds": { "max_cut": 4000, "max_plunge": 800, "rapid_estimate": 5000 },
  "spindle": { "control": "pwm", "min_rpm": 8000, "max_rpm": 24000, "directions": ["cw"], "spinup_s": 3.0 },
  "tool_change": { "type": "manual", "procedure": "split_files" },
  "controller": { "dialect": "grbl-1.1", "overrides": {} },
  "wcs_hint": { "G54": [150, 150, -40] }
}
```

The same router with a 4th axis along X adds one axis and names it on the part side:

```json
{ "name": "A", "kind": "rotary", "dir": [1, 0, 0], "pivot": [0, 150, -40],
  "range": "continuous", "max_feed": 7200, "max_accel": 3600 }
```
```json
"kinematics": { "part_side": ["A"], "tool_side": ["X", "Y", "Z"] }
```

* `kinematics` is a **serial chain** (§5.1), not a list of machine types. One model covers
  3-axis machines, a 4th axis on the table, trunnion tables (`"part_side": ["A", "C"]`), and
  head-head or head-table 5-axis machines.
* `axes[*].kind`: `linear` | `rotary`. A rotary axis has `dir` (positive rotation by the
  right-hand rule), `pivot` (a point on the axis, in machine coordinates; nominal, a setup can
  override it with a measured value), `range` (`{ "min", "max" }` in degrees, or `"continuous"`),
  and feeds in deg/min.
* v1 reads and validates every machine definition, rotary axes included, so a 4-axis machine
  can run 3-axis jobs. v1 posts never emit rotary words. A job that would need a rotary joint to
  move returns `unsupported_axis_mode`.
* `tool_change.procedure`: `m6` | `m6_then_probe` | `pause_m0` | `split_files`. GRBL 1.1 ignores or
  rejects M6 depending on version, so the default for GRBL is `split_files` (one file per tool).
  See the tool-change rule in §6.1.
* `wcs_hint` is optional. When present, the oracle checks the machine envelope in absolute
  machine coordinates. When absent, it checks only the *span* of the program against the axis
  travel and says so in the report.
* The machine library ships as data in `machines/`. Users add their own without recompiling.

### 5.1 Kinematic chains (`pathcraft-kin`, L0)

```text
Chain { part_side: [JointId], tool_side: [JointId] }    # each ordered from the machine base outwards
Joint { id, kind: Linear | Rotary, dir: UnitVec3, pivot: Vec3 (rotary only), range, max_feed, max_accel }
fk(chain, joints) -> Pose                                # tool tip and axis in the workpiece frame
ik(chain, pose, prev: Joints, hints) -> Result<Joints, IkError>
unwrap(prev: Joints, next: Joints) -> Joints             # continuous rotaries: nearest equivalent angle
```

* By G-code convention, linear axis values are the tool's position relative to the workpiece,
  whichever side physically moves. So only rotary joints need a side in the chain.
* `ik` enumerates every solution within the joint ranges and picks one deterministically: the IR
  hints if present, otherwise the least rotary travel from `prev`, with ties broken by joint order
  and then by the smaller angle. A singular pose (tool axis parallel to a rotary axis, where the
  angle is undefined) keeps the previous angle if that is a solution, and otherwise returns
  `IkError::Singular`. It never picks an arbitrary angle.
* v1 builds the data types, the full `fk` and an `ik` for chains without rotary motion. `fk` is
  tested against hand-computed 4- and 5-axis poses, so the oracle's interface is final before M6.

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
  decimals: { mm: 3, inch: 4, deg: 3, feed: 0, rpm: 0 },
  arcs: { ijk: true, r: false, planes: [G17], max_radius, min_radius, linearize_tol: 0.002 },
  canned_cycles: { g81, g82, g83, g73 } -> bool,     # false ⇒ expand to G0/G1 (default: false everywhere; opt-in per machine)
  comments: Paren | Semicolon | None,  max_line_len: Option<usize>,
  line_numbers: Off | Every(n),  program_delims: Option<'%'>,
  preamble: [Word],   postamble: [Word],             # see below
  tool_change: M6 | M6Probe | PauseM0 | SplitFiles,
  supports: { g43: bool, g64: Option<f64>, g91_1: bool, unit_words: bool, m7: bool, m8: bool, g53: bool },
  rotary: { words: [A | B | C], wrap: Continuous | Shortest | Signed,      # how the controller treats
            feed_mode: InverseTime | DegPerMin | None, tcp: None | G43_4 }, # rotary moves; empty = no rotaries
  # never emitted by any dialect: G28, G28.1, G30, G92, G10, G41/G42, R-format arcs, N numbers
  # (semantics diverge across controllers; see §6.2)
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
* **Rotary output** (designed now, built in M6). Per block: inverse kinematics (§5.1), then
  unwrapping, then joint-space subdivision to `linearize_tol`, then feed conversion (inverse time
  where the dialect supports it, otherwise an error), then words. Rotary joints move only on the
  clearance surface unless the block is `Simultaneous`. v1 posts implement the `Fixed(+Z)` path
  and return `unsupported_axis_mode` for anything else.
* **Errors, never omissions**: unsupported tool axis, rotary axis, inch output on a dialect
  without G20, or a feed above machine limits all return `PostError` with the op id and IR
  index.

### 6.1 Safe common subset (the default output)

What every dialect emits unless its `Dialect` value enables more. It is engineering judgment
[J] built on the controller documentation; §6.2 gives the hazards behind it. Tags and source
keys are defined in §7.6.

- **Motion** (proposed, open: D12). G0, G1, G2, G3, IJK center format only, with the I/J/K word for each plane axis always emitted explicitly (even when 0, which avoids GRBL error 35 when an offset is omitted [V] GR-IF).
  - Arcs ≤ 180° per block. Split full circles (GR-FAQ advice [V]; GRBL has no P word [V]).
  - Helical Z is allowed in G17.
  - G18/G19 arcs are only emitted when the profile flag `arcs_xz_yz` is set (all listed controllers document G17–G19 except where noted). Otherwise linearize.
- **Arc accuracy.** Guarantee |r_start − r_end| ≤ 0.001 mm (0.00004 in). That beats the strictest documented limit, NIST/Mach3 0.002 mm [V]. Linearize arcs with r < ~0.05 mm or r > ~5 m (helps with GRBL error 33 [V] GR-IF) [J].
- **Modes.** G17, G20/G21, G90, G94, G54..G59. G91 is never used for toolpaths.
- **Spindle and coolant.** M3 S…, M5, M7/M8, M9. Never M7 and M8 on the same line (grblHAL [V] GH-REF). M4 only on request.
- **Program.** M0 (optional pause), and M30 at the end (also M2).
- **Tool changes** (proposed, open: D13). By default, emit `M5`, a safe-Z retract, `(MSG, …)` or a comment, then `M0`. Emit `T… M6` only when the profile enables it (grblHAL with tool change, LinuxCNC, Mach, UCCNC, Centroid, MASSO, Carbide Motion).
- **Never emitted by default.**
  - G28/G30/G28.1, G92, G10.
  - G41/G42 (CAM computes the compensated path) (proposed, open: D11).
  - Canned cycles: drilling is expanded into G0/G1 moves.
  - G64/G61, G43, R-format arcs.
  - Expressions, parameters, O-words, `%`.
  - Block delete `/`, N numbers, checksums.
- **Formatting.**
  - Uppercase.
  - One space between words, or none.
  - Fixed decimals: mm 3 dp (feed 1 dp), inch 4 dp (feed 2 dp). The feed decimals differ from
    the `Dialect` example above (`feed: 0`); see the roadmap "Open" list.
  - Always a leading digit (`0.5`, not `.5`). No trailing-zero requirement. No exponent notation (NIST number grammar has none [V] NIST §3.3.2.1).
  - `-0.000` normalized to `0.000`.
  - Lines ≤ 70 characters [J; GRBL's limit is undocumented, and the 128-character RX buffer is [V] GR-IF].
  - Comments `( … )` only, with no nested `(` or `)` inside and ASCII only.
  - LF line endings (NIST accepts CR, LF or both [V]).
- **Safe-Z move.** Use `G53 G0 Z<machine_safe>` only on controllers that document G53: GRBL, grblHAL, LinuxCNC, Mach, UCCNC, Centroid, MASSO [V]. Not Carbide Motion (G53 not listed) [V] C3D, and not Marlin or Smoothie (different semantics). Otherwise retract to a work-Z clearance height. This differs from the postamble above, which retracts in the WCS; see the roadmap "Open" list.
- **Motion words.** Repeat the motion word on every motion line. The modal form is legal per NIST [V], but this protects Marlin [V] and makes hand-editing safer [J].

### 6.2 Cross-controller hazards

Why the safe common subset (§6.1) and the "never emitted" list look the way they do. Each item
is a documented divergence between controllers; a post that ignores one can crash a machine.

1. **Leftover modal state.** NIST/LC M2/M30 do not reset G20/G21 or G43 [V] NIST, LC-M. Mach3 and Mach4 store the IJ mode in configuration [V] M3-MAN, M4-MAN. Mach4 recommends a safe start block at the start and after every tool change [V] M4-MAN.
2. **G28 semantics diverge. Do not emit G28 in v1.**

   | Controller | What G28 does |
   |---|---|
   | LinuxCNC, GRBL, grblHAL | Return to a stored position, via an intermediate point that has offsets applied [V] LC-G, GR-CMD, GH-REF |
   | Mach4, Centroid | Intermediate point in work coordinates, so `G90 G28 Z0` plunges to work Z0 first [V] M4-MAN, CEN |
   | Marlin, Smoothie (default) | Homing [V] MAR-G028, SMO |
   | MASSO | Return to machine home [V] MASSO |

   Use `G53 G0 Z<safe>` instead, where supported.
3. **G28.1 semantics diverge.** It is "store position" in LinuxCNC and GRBL [V] LC-G, GR-CMD, and "home axes" in Mach3 and UCCNC [V] M3-MAN, UC-MAN. **Never emit it.**
4. **G61 and G64 diverge.** In Marlin, G61 is "restore position" [V]. In Centroid, G64 toggles smoothing [V]. GRBL rejects G64 (not supported, error 20) [V] GR-CMD, GR-IF. **Emit G64 only for LinuxCNC and Mach3/4.**
5. **Arc IJK mode.** Mach3 and Mach4 may be configured absolute [V]. GRBL, grblHAL and FluidNC support only G91.1 [V]. Centroid, UCCNC and MASSO have no G90.1/G91.1 words [V, absence], so emitting G91.1 there may error [U]. **Emit G91.1 only where it is listed.**
6. **Canned cycles.**
   - GRBL 1.1 rejects them with error 20 [V] GR-WIKI, GR-IF.
   - Marlin "does not implement" them [V].
   - Carbide Motion does not list them [V].
   - grblHAL supports G73/G81/G82/G83 in core [V].
   - The safe default is to **expand drilling into G0/G1 moves**. Canned cycles should be an opt-in per controller.
7. **Comment syntax is not universal.**

   | Syntax | Where it works |
   |---|---|
   | `( )` | NIST, LinuxCNC, Mach3, grblHAL, UCCNC, MASSO, ESP32 [V] |
   | `;` | LinuxCNC, grblHAL, Centroid, Smoothie, ESP32 [V] |
   | `//` | Mach3 [V] |

   Centroid does not document `( )`, and UCCNC uses `;` as a function argument separator. **Default to `( )` and avoid `;`. Use a Centroid-specific `;` mode.** Never put `(` inside a comment (nesting is an error) [V] NIST.
8. **R-format arcs.** R arcs near 180° and 360° are numerically unstable [V] NIST, GR-FAQ. UCCNC silently adjusts too-small R [V], and Marlin doesn't check IJ end points [V]. **Emit IJK only.**
9. **TLO.** M6 does not apply TLO in LinuxCNC [V]. Carbide Motion ignores G43 [V]. MASSO has no G43 [V]. GRBL has only G43.1 [V]. **Emit G43 Hn only for LinuxCNC, Mach3/4, Centroid, UCCNC and PlanetCNC, and only when the user enables it.**
10. **G0 is not always rapid.** Marlin aliases G0 to G1 [V].
11. **M30 side effects.** It may return to machine origin in Carbide Motion [V]. Use a safe Z before M30 [J].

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
  stream of **canonical events in joint space**: `Joints` holds X/Y/Z in absolute WCS millimetres
  plus A/B/C in degrees for the axes the program uses.
  `Rapid{from,to}`, `Linear{from,to,f,feed_mode}`, `Arc{from,to,center,normal,ccw,turns,f}`,
  `Dwell`, `Spindle{rpm,dir}`, `ToolChange{t}`, `Coolant`, `Stop`, `End`, each with source line
  and column. Turning joints into tool poses is the oracle's job (§8.2), not the parser's.
* Rotary words and inverse-time feed (`G93`) are parsed in v1. How a controller wraps rotary
  angles is a dialect option. An arc block that also moves a rotary axis is an error.
* Canned cycles G81/G82/G83/G73 are expanded into canonical rapids and feeds, so the simulator
  sees exactly what the controller will do (R plane, G98/G99).
* **Unsupported means an error, not a skip**: G41/G42 (pathcraft never emits them and the oracle
  does not model them), G68 rotation, G51 scaling, macros, `O` subroutines, and parameters `#`
  are rejected with a location. The oracle cannot verify what it cannot interpret.
* The dialect is a parser option, because some semantics differ (e.g. GRBL's arc radius tolerance,
  or whether M6 is an error). The default is strict RS274NGC.

The detailed rules below build on the controller documentation. Tags and source keys are defined
in §7.6.

### 7.1 Lexical layer

- **Encoding.** ASCII. Accept UTF-8 only inside comments.
- **Line endings.** CR, LF or CRLF [V] NIST §3.3.
- **Line length.** Warn above 256 characters (NIST/LC [V]). Warn above a profile limit, e.g. 70 for GRBL-family [J].
- **Whitespace.** Spaces and tabs are ignored outside comments, even inside numbers (`x +0. 12 34`) [V] NIST §3.3. *Strict mode* rejects whitespace inside numbers; it is legal but suspicious [J].
- **Case.** Case-insensitive outside comments [V].
- **Blank lines** are ignored [V].
- **Block delete.** A leading `/` is accepted. Default: treat the line as executed and flag a warning [J] (the NIST default switch is off, so the line executes [V] NIST §2.2.2).
- **Program markers.** `%` lines follow the NIST rule: the opening `%` must have a closing one, and content after the second `%` is ignored [V] NIST §3.1. Also accept Mach-style "a line starting with `%` is a comment" as a warning [V] M3-MAN.
- **Line numbers.** `N` must come first after `/`. Accept up to 7 digits (GRBL range 1–9,999,999 [V] GR-IF) and `N<int>.<int>` (LinuxCNC [V] LC-OV). Warn above 5 digits (NIST [V]). N is not a word, and duplicates are allowed [V] NIST §3.3.1.
- **Comments.**
  - `( … )`: an unclosed `(` at end of line is an error, and a `(` nested inside a comment is an error [V] NIST §3.3.4.
  - `;` runs to the end of the line [V] LC-OV, except inside parentheses [V] LC-OV.
  - `(MSG, …)` is surfaced as a message [V] NIST.
  - Optional dialects: `//` (Mach3 [V]) and `:` (Centroid visible comment [V]).
  - Comments are preserved in the AST for round-tripping.
- **Numbers.** `[+-]? digits* ('.' digits*)?` with at least one digit. No exponent [V] NIST §3.3.2.1. Parse with a decimal-exact parser (or f64, keeping the source text), keeping ~17 significant digits [V].
- **Integer-valued words.** G, M, T, H, D, P-for-G10, L and N: values within 1e-4 of an integer are treated as integers [V] LC-OV. G and M take a single decimal digit (G91.1, G38.2, G59.3).
- **Words.** A letter followed by a real value [V] NIST §3.3.2. Letters accepted: A B C D F G H I J K L M N P Q R S T X Y Z, plus U V W as an unsupported-axis warning.
- **Unsupported constructs.** `#`, `[`, `O` (expressions, parameters, O-words) produce an **error "unsupported construct"** in v1. pathcraft never emits them, and silently mis-reading them is unsafe [J].
- **Checksums.** A trailing `*<int>` (RepRap host protocol, [U]) is accepted and verified in a "marlin" read mode. Otherwise it is an error [J].

### 7.2 Modal groups to model (NIST Table 4 [V], with LinuxCNC/GRBL additions [V] LC-OV, GR-CMD)

| Group | Members | Default (pathcraft read-back assumption) |
|---|---|---|
| G0 (non-modal) | G4, G10, G28, G28.1, G30, G30.1, G53, G92, G92.1, G92.2, G92.3 | — |
| G1 motion | G0, G1, G2, G3, G38.2–G38.5, G73, G80, G81–G89 | G0 (GRBL [V]) or G1 after M2 (NIST [V]). The file must set it before use. |
| G2 plane | G17, G18, G19 | G17 |
| G3 distance | G90, G91 | G90 |
| G4 arc distance | G90.1, G91.1 | G91.1 (LC [V]). Warn if a file uses arcs without declaring it. |
| G5 feed mode | G93, G94, G95 | G94 |
| G6 units | G20, G21 | **No safe default.** Warn if motion appears before G20/G21 (Centroid default inch, GRBL default mm [V]). |
| G7 cutter comp | G40, G41, G42, G41.1, G42.1 | G40 |
| G8 tool length | G43, G43.1, G43.2, G49 | G49 |
| G10 return mode | G98, G99 | G98 |
| G12 coordinate system | G54–G59, G59.1–G59.3 | G54 |
| G13 path control | G61, G61.1, G64 | Unknown (controller config) |
| M4 stopping | M0, M1, M2, M30, M60 | — |
| M6 tool change | M6 | — |
| M7 spindle | M3, M4, M5 | M5 |
| M8 coolant | M7, M8, M9 | M9. M7 and M8 may both be active [V] NIST, but **pathcraft rejects them on the same line** (grblHAL [V]). |
| M9 overrides | M48, M49 | M48 |

The reader keeps a state struct of these groups plus F, S, T, the current position, the WCS index, the last tool and the active H. Hand-edits are interpreted per controller profile, so a profile can mark a code "unsupported", which gives an error.

### 7.3 Per-line semantics

1. **Order.** Words may appear in any order [V] NIST §3.3.6. Execute in NIST Table 8 order [V] NIST §3.8:
   1. comment
   2. G93/G94
   3. F
   4. S
   5. T
   6. M6
   7. M3/M4/M5
   8. M7/M8/M9
   9. M48/M49
   10. G4
   11. plane
   12. units
   13. G40–G42
   14. G43/G49
   15. WCS
   16. G61/G64
   17. G90/G91
   18. G98/G99
   19. G28/G30/G10/G92
   20. motion (G53 modifier applies)
   21. M0/M1/M2/M30

   Note that **G20/G21 on the same line as coordinates takes effect before the motion.**
2. **Modal motion.** A line with axis words and no motion G uses the current motion mode [V] NIST §3.3.7. Read this as a warning-free implicit G1/G0, but flag it in "marlin" mode [V] MAR-G080.
3. **Axis words while G80 is active** are an error, unless a group 0 axis-using code is present [V] LC-G, NIST.
4. **Group 0 plus group 1** on one line, both using axis words, is an error [V] NIST §3.4.
5. **G53** applies to its line only, needs G0 or G1, and is an error with G41/G42 active [V] LC-G.
6. **G2/G3.**
   - The plane determines the axis and offset pairs: G17 → X Y with I J; G18 → X Z with I K; G19 → Y Z with J K [V] NIST.
   - Center format errors [V] NIST, LC-G:
     - both in-plane offsets missing;
     - an offset for an axis outside the plane (warning);
     - **radius mismatch above the profile tolerance**. Default 0.002 mm / 0.0002 in (NIST [V]). LinuxCNC mode uses LC-G's "(.05 inch/.5 mm) OR ((.0005 inch/.005mm) AND .1% of radius)" [V].
   - Also error if G90.1 is active and an offset is missing [V] LC-G.
   - R format errors: both plane axes omitted, or end point equal to start point [V] NIST. Warn when the sweep is within 165–195° or above 345° [V] NIST.
   - P word: integer turns. GRBL profile gives an error [V] GR-WIKI.
   - Zero radius is an error [J].
7. **G93** with G1/G2/G3 and no F is an error [V] LC-G. A switch to G94 without F is an error per LinuxCNC [V] LC-G (lenient mode: warning).
8. **Feed.** A feed move with F = 0 or F never set is an error [J; GRBL behaviour for this is [U]].
9. **Repeated letters** on one line (other than G/M per group rules) are an error [V] NIST §3.3.5. More than 4 M words is an error [V].
10. **G41/G42** are rejected in v1 (above; proposed, open: D11). If D11 allows them, these rules
    apply: G41/G42 while compensation is already on is an error. G41/G42 in G19 is an error. An arc directly after G40 is an error [V] LC-G. Warn in all non-LinuxCNC profiles.
11. **G28/G30** with G41/G42 active is an error [V] LC-G. In all profiles, emit a hazard warning that semantics differ by controller (§6.2).
12. **M2/M30** apply the NIST reset list [V] NIST §3.6.1. Lines after the program end are ignored with a warning [V] NIST §3.1.
13. **Unknown G/M codes** for the selected profile are an **error**, never a silent skip. This mirrors GRBL error 20 [V] GR-IF.
14. **Coordinates.** Track absolute vs work coordinates. Under G91, axis words are increments; under G91.1, I/J/K are offsets from the start; under G90.1, they are absolute.

### 7.4 Errors and warnings to raise (a minimal catalogue)

| Code | Condition | Source |
|---|---|---|
| E-PAREN | `(` not closed by end of line, or `(` nested inside a comment | NIST §3.3.4 |
| E-PERCENT | Opening `%` without a closing `%` | NIST §3.1 |
| E-NUM | Malformed number: no digits, two decimal points | NIST §3.3.2.1 |
| E-WORD | Unknown letter, or letter without a value | NIST §3.3 |
| E-DUPWORD | Same letter twice; two G codes from one modal group; two M codes from one group; more than 4 M words | NIST §3.3.5; GRBL err 21 |
| E-UNSUPPORTED | Code unsupported by the active profile | GR-IF err 20 |
| E-G0G1 | Group 0 and group 1 on the same line, both using axis words | NIST §3.4 |
| E-G80AXIS | Axis words while G80 is active | LC-G |
| E-ARC-NOOFFSET | Missing in-plane I/J/K (or both under G90.1) | NIST; LC-G; GRBL err 35 |
| E-ARC-RADIUS | Radius mismatch above tolerance | NIST §3.5.3.2; LC-G |
| E-ARC-R | R arc with no in-plane end point, or end = start | NIST §3.5.3.1 |
| E-ARC-P | P word on G2/G3 under the GRBL profile | GR-WIKI |
| E-INVTIME-F | G93 motion without F | LC-G |
| E-G53 | G53 without G0/G1, or with comp on | LC-G |
| E-COMP | G41/G42 errors | LC-G |
| E-UNITS-MID | G20/G21 changed after motion (configurable) | [J] |
| E-CONSTRUCT | `#`, `[ ]`, O-words in v1 | [J] |
| W-NOUNITS | Motion before any G20/G21 | [J]; CEN/GR-CMD defaults differ |
| W-NOARCMODE | Arcs before G90.1/G91.1 on a Mach profile | M3-MAN, M4-MAN |
| W-G28 | G28/G30/G28.1 present | §6.2 |
| W-RARC | R-format arc near 180° or 360° | NIST |
| W-LONGLINE | Line longer than the profile limit (256 NIST) | NIST; GR-IF err 11 |
| W-NDIGITS | N with more than 5 digits | NIST §3.3.1 |
| W-AFTEREND | Content after M2/M30 or after the second `%` | NIST §3.1 |
| W-BLOCKDEL | `/` lines present | NIST §2.2.2 |
| W-M7M8 | M7 and M8 on one line | GH-REF |

### 7.5 Round-trip requirement

The reader must parse every line pathcraft emits for every v1 profile with zero errors and zero warnings except W-G28 (never emitted). A golden test should run post → parse → re-simulate and compare positions within 1e-6 [J].

### 7.6 Tags and source keys

Tags in §6 and §7: **[V]** verified in the cited document, **[U]** unverified (not in official
docs, or only in secondary sources), **[J]** engineering judgment with no document behind it.
Sources were last checked on 2026-10-22.

| Key | Source |
|---|---|
| NIST | Kramer, Proctor, Messina, *The NIST RS274NGC Interpreter – Version 3*, NISTIR 6556, 2000: https://tsapps.nist.gov/publication/get_pdf.cfm?pub_id=823374 |
| LC-OV | LinuxCNC G-code overview: https://linuxcnc.org/docs/html/gcode/overview.html |
| LC-G | LinuxCNC G-codes: https://linuxcnc.org/docs/html/gcode/g-code.html |
| LC-M | LinuxCNC M-codes: https://linuxcnc.org/docs/html/gcode/m-code.html |
| GR-CMD | GRBL v1.1 Commands (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Commands |
| GR-IF | GRBL v1.1 Interface (wiki): https://github.com/gnea/grbl/wiki/Grbl-v1.1-Interface |
| GR-WIKI | GRBL wiki home: https://github.com/gnea/grbl/wiki |
| GR-FAQ | GRBL FAQ: https://github.com/gnea/grbl/wiki/Frequently-Asked-Questions |
| GH-REF | grblHAL G-code & M-code reference: https://grblhal.org/docs/reference/gcode/ |
| ESP32 | Grbl_Esp32 wiki, Supported GCodes (FluidNC predecessor): https://github.com/bdring/Grbl_Esp32/wiki/Supported-GCodes |
| M3-MAN | *Using Mach3Mill*, Rev 1.84: https://www.machsupport.com/wp-content/uploads/2013/02/Mach3Mill_1.84.pdf |
| M4-MAN | *Mach4 CNC Controller Mill Programming Guide* v1.1 build 3775 (2014): http://www.machsupport.com/wp-content/uploads/2014/05/Mill%20GCode%20Programming.pdf |
| UC-MAN | UCCNC users manual, manual 1.0047 for software 1.2113: https://www.cncdrive.com/UCCNC/UCCNC_usersmanual.pdf |
| MAR-xxx | Marlin G-code pages, e.g. https://marlinfw.org/docs/gcode/G002-G003.html (the individual page is cited each time) |
| SMO | Smoothieware supported G-codes: https://smoothieware.org/supported-g-codes |
| MASSO | `G21` / `G17 G90 G94` / `G40 G80` / `G54` | **No G43/G49 or G91.1** [V, absence] MASSO. |
| CEN | Centroid CNC12 v5.40+ Mill Operator Manual: https://www.centroidcnc.com/centroid_diy/downloads/operator_manuals/centroid-cnc12-mill-operator-manual.pdf (index: https://www.centroidcnc.com/centroid_diy/centroid_manuals.html) |
| C3D | Carbide 3D, Supported G-codes (Carbide Motion): https://guides.carbide3d.com/faq/supported-gcodes/ |

---

## 8. Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

The oracle judges programs. It never generates them. Its design priorities, in order: **independent,
simple, correct, then fast.**

### 8.1 Inputs

```text
verify(gcode_text, VerifyInput {
    part: Mesh (in WCS),           stock: StockShape (in WCS),
    tools: BTreeMap<u32, tool::Cutter>,    # by T number
    kinematics: kin::Chain,        # data only; the oracle has its own forward kinematics
    limits: Limits { axes: [min,max,max_feed] (linear and rotary), max_cut_feed, rpm: [min,max], wcs_origin: Option<Vec3> },
    expect: Expectations { allowance_xy, allowance_z, scallop_max, safe_z, rapid_policy, ignore_regions: [] },
    resolution: Resolution { cell: 0.05 mm, ... },   # from tolerances.json
}) -> Report
```

The oracle has no `Job` type. The engine (or the CLI `verify` command) converts job data into these
plain inputs. Because the oracle cannot see `Job`, it cannot share its bugs.

### 8.2 Pipeline

1. **Parse and interpret** with `pathcraft-gcode`. Any parse error fails the program. A word
   for an axis the machine does not have fails it too.
1b. **Forward kinematics** (`oracle::fk`, the oracle's own implementation). Every joint-space
   event becomes a `PoseSegment` (tool tip and axis in the workpiece frame). Moves in which a
   rotary joint changes are subdivided *in joint space*, as the controller interpolates them,
   until the pose path deviates by less than `cell/20`; that bound is added to the check
   tolerances. In v1 no rotary joint moves, so this step is the identity, but it runs and is
   tested.
2. **Static checks** over canonical events (no geometry):
   * The preamble sets units, plane and distance mode explicitly before the first motion.
   * `F` is set before the first feed move. Per-axis feed component `|Δxᵢ|/|Δx|·F ≤ axis.max_feed`.
     `F ≤ max_cut_feed`.
   * `S` is within `[min_rpm, max_rpm]` whenever the spindle is on. No feed move into stock with
     the spindle off (checked in step 3).
   * Every `T` used has a tool definition.
   * Envelope: every endpoint, and the extreme points of every arc (axis-aligned bbox of the arc),
     lies within the axis travel. Rotary joints stay within their `range`, and their feed
     (deg/min, from `G93` blocks too) within `max_feed`. This is absolute if `wcs_origin` is known, otherwise a span check
     plus a warning.
3. **Simulation** through the `StockModel` trait:

```rust
pub trait StockModel {
    fn from_stock(shape: &StockShape, res: &Resolution) -> Self;
    /// Remove the volume swept by `cutter` moving along `seg` (tip and tool axis in the
    /// workpiece frame); report contact. Motion the model cannot represent is an error.
    fn sweep(&mut self, cutter: &CutterShape, seg: &PoseSegment) -> Result<Contact, Unsupported>;
    // Contact { removed_volume, max_depth, cells }
}
/// Extra queries for models with one height per XY column (3-axis only).
pub trait HeightField: StockModel {
    fn height_at(&self, x: f64, y: f64) -> Option<f64>;
}
```

   v1 implements **`Heightmap`**, a regular XY grid over the stock bbox plus the largest tool
   radius. It stores one `f32` top-of-material per cell, sampled at the **cell centre**. It
   returns `Unsupported` for any segment whose tool axis is not +Z. M6 adds `TriDexel` (dexels in
   three directions, after Van Hook and Benouamer & Michelucci) behind the same trait; voxel
   models may follow for 5-axis.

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
     `rapid_contact`. Rapids that rotate a joint are swept over the whole angle interval (M6).
   * A **feed move that removes material with the spindle off** is an error.
   * **Shank/holder**: the shank (above flute length) is swept like a flat cutter of the shank
     radius at `z_tip + flute_length`. Any removal is `shank_contact`.
   * Fixtures (`KeepOut`) are a second heightmap of obstacles. Workpiece-frame fixtures turn
     with the part; machine-frame ones do not (this matters from M6 on). Any tool, shank or holder contact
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
   * The comparison below is defined on height fields. Tri-dexel models get their own
     comparison in M6; the report format stays the same.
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

### 8.3 Proposed tolerances (`oracle/tolerances.json`) **[ORACLE] (proposed, open: D6)**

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
| Rapid clearance | Rapids across the part stay on or outside the clearance surface (`z ≥ safe_z` for a plane, `r ≥ safe_r` for a cylinder). Vertical G0 descents must stop ≥ **1.0 mm** above the simulated stock under the full tool footprint | "Rapid below safe Z" is an error, not a warning. A keep-down rapid policy is a later, opt-in mode (`rapid_policy = clearance(2.0 mm)`). |
| Feed limits | exact (relative tolerance 1e-9 after unit conversion) | Hard machine limits. |
| RPM limits | exact | Same. |
| Envelope | exact (0 mm margin), tool tip position | Holder or stick-out envelope comes later with holder geometry. |
| Post arc rounding | radius mismatch ≤ **0.001 mm** after rounding; IJK only, never R-format; ≤ 180° per block | Beats the strictest *documented* controller limit (NIST RS274NGC / Mach3: 0.002 mm). GRBL's limit is not documented. See §6.1. |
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
| Inverse kinematics | Solution choice follows the fixed policy in §5.1 (hints, least travel, fixed tie-breaks). No iterative solver whose result depends on start values or thread count. |
| IDs | Op ids and region ids are deterministic (sequential, or derived from the input). No UUIDv4. |
| Inputs | Part files are hashed. Import is deterministic (stable triangle order). |

Golden tests (`tests/golden/<case>/`) store `job.json`, `expected.nc`, `expected.verify.json`.
`cargo xtask golden --bless` rewrites them, and the diff is reviewed in the PR. CI runs goldens on
three OSes plus `wasm32-wasip1` (via wasmtime).

---

## 11. The wasm boundary

* **Must compile to `wasm32-unknown-unknown`**: geom, mesh, tool, kin, job, ir, import, strategy,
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

## 12. Multi-axis design

pathcraft targets 3-, 4- and 5-axis milling; v1.0 machines in 3 axes (**proposed, open: D22**). The rule
for v1: **every format and interface already has its multi-axis shape. The 3-axis
implementation fills in one case and rejects the others with `unsupported_axis_mode`.** Later
milestones add implementations, not file-format migrations.

| Area | In the v1 format or interface | v1 behaviour | Built later |
|---|---|---|---|
| IR (§4) | `Pose` with tool axis and joint hints; `Block.axis_mode`; `Reorient` item; tool-tip feed | `Fixed`, axis +Z, no hints | M6: `Indexed` via `Reorient`. M7: `Simultaneous` |
| Job operations (§3) | `tool_axis: Fixed \| Indexed \| Wrapped \| Simultaneous` | `Fixed(+Z)` only | M6: `Indexed`. M7: `Wrapped`, `Simultaneous` |
| Job setups (§3) | `workholding`, `clearance: Plane \| Cylinder`, fixture `frame`, `Cylinder` stock | `Table`, `Plane` | M6: `Rotary`, `Cylinder` clearance |
| Machine data (§5) | serial kinematic chain with rotary joints | rotary joints read and validated, never moved | M6: one part-side rotary. Later: two-joint chains (3+2, 5-axis) |
| `pathcraft-kin` (§5.1) | `Chain`, `fk`, `ik`, `unwrap` | full `fk`; `ik` without rotary motion | M6: one-rotary `ik`. Later: two rotaries, singularity handling |
| Post (§6) | `rotary` dialect table, `deg` decimals, feed conversion | no rotary words | M6: rotary output, joint-space subdivision. M7: inverse-time feed |
| G-code parser (§7) | joint-space events with A/B/C, `G93` | parsed; the oracle rejects axes the machine lacks | — |
| Oracle (§8) | `kinematics` input, own FK, pose-based `StockModel::sweep` | FK runs (identity); `Heightmap` rejects axis ≠ +Z | M6: `TriDexel`, rotary rapid envelope, holder and shank collision |
| Tool (§3) | holder stack, `gauge_length` | clearance warnings only | holder collision checks once the axis tilts |
| Strategy trait | takes a `ToolAxisPolicy`, works in the workpiece frame | `Fixed(+Z)` | M6: indexed = the 3-axis strategies in a rotated frame. M7: wrapped strategies on an unrolled cylinder |

Readiness is tested, not assumed (roadmap M0): a job with `tool_axis: Indexed`, a setup with
rotary workholding, and G-code with an A word on a machine without A each return a typed error
with a location, and `kin::fk` and `oracle::fk` agree with hand-computed 4- and 5-axis poses.

---

## 13. Error handling and safety mechanics

* Lints: `clippy::unwrap_used`, `expect_used`, `panic`, `unreachable`, `todo`, `unimplemented` =
  **deny** in non-test code (a `#![deny(...)]` in every crate; `clippy.toml` allows them in tests),
  plus `indexing_slicing` in the oracle, gcode, mesh and import crates, which read untrusted bytes.
  `#![forbid(unsafe_code)]` in every crate.
* Untrusted input (files, job/machine/tool JSON, CLI and MCP params) is validated at the boundary:
  NaN and infinite coordinates are rejected, input-sized allocations are capped (triangles, grid
  cells, G-code line length), arithmetic on counts and offsets is checked, and recursive or
  iterative structures (offset trees, B-rep topology, canned-cycle expansion) have depth or step
  limits. Exceeding a cap is an error with a location, never a silent truncation.
* **Last-resort guard.** The native front ends (`apps/*`) wrap `Registry::invoke` in
  `catch_unwind` (release profile keeps `panic = "unwind"`). An escaped panic becomes
  `CommandError { code: "internal_panic" }`, and the session is restored from before the command.
  The `Host` writes output files atomically (temporary file, then rename) as a command's last
  step, so a panic can never leave partial G-code behind. wasm builds abort on
  panic, so the guard is a safety net only; the lints and input rules are the real defence.
  `tests::every_command_survives_empty_params` runs every registry command with empty and garbage
  params and asserts an error, not a panic.
* Errors are typed per crate (`thiserror`). The engine maps them to `CommandError { code, message, location }`.
* Strategies return `Result<(Toolpath, Vec<Diagnostic>), StrategyError>`. Unreachable regions are
  `Diagnostic::warning("unreachable", Location::Region(..))`.
* Multi-axis input that a build cannot machine (tool axis, axis mode, rotary motion, rotary
  workholding) returns the shared code `unsupported_axis_mode` with a location, from job
  validation, `ir::validate`, the post and the oracle alike.
* The pipeline cannot write a program that failed verification. `job.run` returns the report and
  an error, and leaves the output file unwritten. `--unsafe-skip-verify` does not exist.
