# PathCraft architecture

> **Last reviewed:** 2026-10-28 (M2 close)

Status: the design, as built on `main` and as planned; each part says what is built
(**Built:**) or which milestone adds it. Text marked
**(proposed, open: Dn)** is a recommendation waiting for an owner answer. It is not binding, and
work that depends on it is blocked (see AGENTS.md, "Owner questions"). Items marked **[ORACLE]**
belong to the owner and cannot change without the owner's approval (see AGENTS.md rule 1 and
[oracle.md](oracle.md)).

---

## 1. Goals and non-goals

| Goal | How the architecture serves it |
|---|---|
| Safe, verified G-code | An independent oracle replays the *emitted text* and must pass every program before it is written out (§8, [oracle.md](oracle.md)). |
| One feature surface for UI, CLI and MCP | Every capability is a registry command called by id (§9). |
| Reviewable, layered code | Layered crates, checked by `cargo xtask layers` (§2). |
| Reproducible output | Deterministic pipeline: same job + same version gives byte-identical G-code (§10). |
| Browser build stays possible | L0–L5 and the L4½ crates (oracle, reference) compile to `wasm32-unknown-unknown` (§11). |
| Part files stay private | No network access at all: no telemetry, no update check, no remote MCP (§9, §13). Users' part files are often under NDA. |
| Universal multi-axis CAM | PathCraft aims at 3-, 4- and 5-axis milling. v1.0 machines in 3 axes, but the v1 formats and interfaces already have their multi-axis shape: workpiece-frame poses with a tool-axis vector in the IR, a tool-axis policy per operation, kinematic chains as machine data, a clearance surface instead of a safe Z, joint-space G-code events, and a pose-based stock model (§12). Anything a build cannot machine is rejected with an error, never approximated. |

Non-goals for v1.0: generating or verifying 4- and 5-axis toolpaths (M6 and later;
the formats are ready for them, §12), lathe and mill-turn, a machine sender,
scripting inside posts, and cloud features. v1 writes files only. A sender (streaming, jogging,
probing, hold and resume) adds failure modes the oracle cannot see, such as lost bytes, buffer
overruns or a resume from the wrong line; if one comes after 1.0, it is a separate crate, not
reachable from MCP, with its own safety review and owner decision.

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
          |                              ┊   pathcraft-reference (2D verification part, D36)
          |                              ┊     uses ONLY: geom, mesh, job, tool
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
| L0 | `pathcraft-geom` | `Vec2/Vec3` (f64, mm), `UnitVec3`, `Pose` (point + tool-axis vector), `Iso3` rigid transforms and rotations, polylines with arcs (bulge), polygons with holes, offsetting and regions from loops (PathCraft's own, see below), the planar arrangement of polygons (faces with holes) and ear-clipping triangulation, robust predicates, `libm` wrapper for deterministic trig | external only |
| L0 | `pathcraft-mesh` | Indexed triangle mesh, STL read/write (binary and ASCII, from bytes); the BVH over its triangles and the drop-cutter for flat, ball and bull-nose cutters (M3.6, §3), and the cutter fed along a segment (M3.8); the Z-level strategy slices the part itself (`strategy::zlevel`, M3.9; the oracle has its own BVH) | geom, tool (the cutter profile) |
| L0 | `pathcraft-tool` | Cutter shapes (flat, ball, bull, V-bit, drill, chamfer, engraver), holder stack, tool data types; *data plus profile function* | geom |
| L0 | `pathcraft-kin` | Kinematic chains: linear and rotary joints, axis directions, pivots, limits. Forward and inverse kinematics, rotary unwrapping (§5.1) | geom |
| L1 | `pathcraft-job` | Pure serde job model: parts, stock, setups, WCS, machine definition, tool library, operations (§3, §5) | L0 |
| L1 | `pathcraft-ir` | Machine-neutral toolpath IR (§4) | L0 |
| L1 | `pathcraft-import` | DXF, SVG, 3MF and STEP (§3) to geom/mesh; tessellation. Takes `&[u8]`, never touches the file system | L0 |
| L2 | `pathcraft-strategy` | `facing`, `profile`, `pocket`, `drill`, `adaptive`, `dropcutter`, `waterline`, `zlevel`, … each in its own module behind a common `Strategy` trait | L0, L1 |
| L3 | `pathcraft-linking` | Leads, ramps, helices, retract policy, ordering (TSP: nearest neighbour on a bucket grid, then 2-opt up to 3000 groups, open path from the tool's position), entries (a ramp descends along the chain's own path, a helix about the centre of each arc of it, and retraces at depth, refused along a chain that rises above its start within the ramp's reach, a 3D pass; a helix through the start, tangent to the first move (an arc's tangent), needs the room the strategy reports and a radius below the tool's; a tool that cannot plunge needs one of them; quarter-arc leads on the waste side of outside and inside profiles, and straight leads along the first and last moves, each within the room the strategy measures for each chain end; the chains' arcs, lead arcs and helix turns are IR arcs), keep-down links; a chain's move up along the axis (a waterline loop's exit) fed at the plunge feed | L0–L2 |
| L4 | `pathcraft-post` | Post processors: IR to joint values (inverse kinematics) to text, driven by dialect data (§6) | L0–L3 |
| L4 | `pathcraft-gcode` | G-code lexer, parser and modal interpreter producing canonical motions (§7) | **L0 only** |
| L4½ | `pathcraft-oracle` (in `oracle/`) | Simulator, verifier, analytic checks (§8) | **geom, mesh, tool, kin, gcode only** |
| L4½ | `pathcraft-reference` (`crates/reference`) | The part a 2D job is verified against without `verify_part` (§3, D36): the job's removals with its own selection reading, as a closed mesh | **geom, mesh, job, tool only** |
| L5 | `pathcraft-engine` | Command registry, session and undo, pipeline (strategy, linking, post, oracle), diagnostics | everything below |
| L6 | `pathcraft-ui-egui` (`crates/ui-egui`), `pathcraft-mcp` (`crates/mcp`) | Front-end libraries: the egui shell and the MCP server. No CAM logic; they parse input and call commands. The UI crate is swappable | engine; geom for display (UI); the job model for loading machine files (MCP, and the UI crate's test harness) |
| L7 | `pathcraft` (`apps/pathcraft`), `pathcraft-cli` (`apps/pathcraft-cli`) | Binaries: the desktop app, and the CLI (subcommands for the common commands such as `run`, `verify` and `render`, `call` for any registry id, and `mcp` for the stdio MCP server). They provide the `Host` (§9) and the last-resort panic guard (§13) | L6, engine, job (the machine library), eframe and winit (the desktop app) |
| — | `xtask` | `ci` (runs every gate below), `layers`, `wasm-check`, `golden`, `verify-corpus`, `floors`, `assets`, `docs` | anything (dev only) |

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
  generated program is verified before it is returned. The verification reference shares the
  column (allow-list `{geom, mesh, job, tool}`, the tool crate for the job's data types only):
  it builds what the oracle judges 2D jobs against, so it must not share the strategies'
  selection code. No L4½ crate may list a generator crate (strategy, linking, post).
* **Offsets are PathCraft's own** (`geom::offset`, after Liu, Yong, Zheng and Sun, "An offset
  algorithm for polyline curves", 2007). The audited crates did not fit §10: `cavalier_contours`
  calls `std` transcendentals throughout and iterates hash maps, `i_overlay` works on integers,
  turns arcs into chords and calls `std` `log2` and `cos`. Arcs stay arcs (profiles can be cut
  with G2/G3), and every result is checked against the definition of an offset in property
  tests. Pieces of the raw offset whose distance to the original falls short by less than
  1e-6 mm are "uncertain" (the overlap at a very shallow corner falls short by only about
  d·θ²/8); chains made only of them are dropped, any other chain that fails to close is an
  error, never a wrong region.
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
* **The drop-cutter lives in `mesh`** (§3, "Spatial index and drop-cutter"), beside the mesh it
  reads, so that the strategies (M3.7, M3.8) and later the engine's previews share one copy; it
  reads the cutter's shape through `tool::Cutter::profile`, so `mesh` allow-lists `tool` at L0.
  It is generator code in a crate the oracle uses for its mesh type and STL reader, so the
  same common-mode rule applies: the oracle keeps its own BVH and sweep and must not call the
  drop-cutter or the index. Its deny-list names `drop_at`, `drop_many`, `for_each_in_xy` and
  `triangles_in_xy`, not yet the index's ray query `ray_hit` (M2b.6, picking in the 3D view;
  roadmap, "Open", an oracle-path change).

### `cargo xtask layers`

* Reads `cargo metadata`. Each workspace crate declares
  `[package.metadata.pathcraft] layer = N` (and `allow = [...]` for the oracle, the reference
  and gcode). The oracle and the reference are `layer = 4.5` and must have an `allow` list that
  names no generator crate; dev tools such as xtask declare `layer = "dev"` and are exempt.
* Fails if any normal or build dependency points to a crate of equal or higher layer, or
  outside an allow-list. A crate named in the `allow` list may share the layer: the other L0
  crates list `pathcraft-geom`, their base.
* Also fails if an L0–L5 or oracle crate depends on a crate on the "native-only" list (`tokio`,
  `wgpu`, `rfd`, `serialport`, …). See §11. Nothing below L6 depends on egui, eframe, winit or rfd.
* `crates/` holds L0–L6; `apps/` holds the L7 binaries.
* The method deny-list is the crate's `deny_calls = [...]` metadata; the grep flags `.name(` and
  `::name(` outside line comments. `allow_calls = { "src/file.rs" = ["name"] }` lifts a listed
  method for that one file (the reference's tab module, D47); an entry for a missing file or an
  unlisted method is an error.
* Every crate's licence field is `MIT OR Apache-2.0`, and each crate root carries the lint header
  of §13.

### Workspace layout

```
crates/{geom,mesh,tool,kin,job,ir,import,strategy,linking,post,gcode,reference,engine,mcp,ui-egui}/
apps/pathcraft/         # desktop app (L7)
apps/pathcraft-cli/     # CLI, including `pathcraft-cli mcp` (L7)
oracle/                 # pathcraft-oracle crate + tolerances.json   [ORACLE]
corpus/<part>/          # reference parts + expect.json              (floors only rise)
tests/golden/<case>/    # expected.nc (expected.T<n>.nc per tool), expected.verify.json
machines/               # machine definition data (*.json)
xtask/
docs/                   # architecture, roadmap detail (one-page summary: ROADMAP.md)
local/                  # gitignored: research notes, STEP corpus (docs/workflow.md, "Companion repositories")
```

### Platforms and toolchain

| Tier | Platforms | Promise |
|---|---|---|
| 1 | Linux x86_64 and arm64, Windows x86_64, macOS arm64; `wasm32` for L0–L5 and the oracle | Goldens run in CI on every one of them, release binaries, byte-identical output (§10) |
| 2 | macOS x86_64, Windows arm64 | Built and released, smoke-tested in CI; goldens best effort |

* Minimum OS versions are the oldest that CI can test: Windows 10/11, macOS 13, Linux with glibc
  2.35 (Ubuntu 22.04 era). The desktop app supports X11 and Wayland. A platform CI does not test
  is not claimed as supported.
* Toolchain: `rust-toolchain.toml` pins one compiler for every build, golden and determinism check.
  The MSRV is that pinned version (`rust-version` in the workspace `Cargo.toml`); both are raised
  together, deliberately, in their own commit. Edition 2024. PathCraft ships as binaries, so an
  older MSRV would cost a second CI job and newer language features while helping almost no one.

---

## 3. Job model (`pathcraft-job`, L1)

This crate holds pure data: `serde` + `schemars` derives and no behaviour beyond
validation.
It is stored as JSON (`*.pcjob.json`). Internally every length is **millimetres**
and every angle is **degrees** in files (radians in code), with no per-job unit setting. The UI
shows mm by default, with a per-user inch preference; a post emits inch programs (G20) when the
machine definition asks for them, and the oracle verifies them by parsing them back. Conversion
happens only at the UI and post boundaries, so the engine has one code path.

**Data file format.** Every data file (job, machine definition, tool library, corpus
`expect.json`) is JSON with a published JSON Schema generated by `schemars`. One parser serves
files, CLI and MCP, which speaks the same JSON.

* Every file has a versioned `schema` field (`"pathcraft.job/1"`, `"pathcraft.machine/1"`, …).
  Changing a format bumps the version (an owner decision, AGENTS.md). Until v1.0, an additive
  change extends the current version instead (D27): a new enum variant or a new optional field
  with a default, so every file that was valid stays valid with the same meaning. Changing a
  meaning or a default, removing or renaming something, or making a field required is a format
  change.
* Writing is deterministic: keys in a fixed order (struct order, `BTreeMap`/`IndexMap`, never
  `HashMap`), so saving the same data twice gives the same bytes (§10).
* Numbers round-trip exactly (`serde_json` feature `float_roundtrip`).
* Files may name their schema (`"$schema"`) for editor completion and validation. JSON has no
  comments, so machine and tool entries have a free-text `notes` field instead.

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
     ├─ rotary_mounted: bool                  # D44: only for a machine with a removable rotary;
     │                                        # default true. Table + mounted: the joint stays at 0,
     │                                        # no rotary word is written, its body is a KeepOut.
     │                                        # Not mounted: a rotary word is an error. Rotary
     │                                        # workholding requires it mounted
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
          ├─ kind: tagged enum { Facing{..} | Profile{..} | Pocket{..} | Drill{..}
          │                      | Dropcutter{..} | Waterline{..} | Zlevel{..} | ... }
          ├─ geometry: GeometrySel { part, faces|edges|curves|regions|all }
          ├─ feeds: { rpm, cut, plunge, ramp, lead } (mm/min)
          ├─ heights: { top, bottom, step_down, allowance_xy, allowance_z } (overrides; measured
          │            along the tool axis, or radially for Wrapped)
          └─ linking: { entry: Plunge|Ramp{angle}|Helix{r,angle}, lead_in, lead_out, retract: Full|Minimum|KeepDown }
```

**Schema 1 in JSON.** The published schemas are `schemas/pathcraft.job-1.json`,
`schemas/pathcraft.machine-1.json` and `schemas/pathcraft.tools-1.json` (the user's tool
library, D58: `{ schema, tools: [{ id, tool, presets, demo, notes }] }`, §9.1), generated
from the types; a test fails when they drift, and
regenerating them for anything but an additive change (D27) is a format change. Enums are written externally tagged in snake_case
(`{"ref": {"id": "…"}}` or `{"inline": {…}}` for the machine, `{"fixed": [0, 0, 1]}` for the
tool axis, `{"facing": {…}}` for the operation kind), except cutters and machine axes, which
carry a `kind` field. A tool-library entry is `{ id, tool, presets }` with the physical `Tool`
of `pathcraft-tool` inside; a preset marked `demo: true` is demo data PathCraft ships (D58),
to be checked against the tool maker's figures. Part transforms are row-major 3×4 matrices (default identity; the
linear part must be invertible; a negative determinant mirrors the part (D43), and the engine
then reverses every triangle's winding and every arc's turning direction, so a mirrored solid
stays closed with outward normals and a mirrored drawing's arcs stay on their mirrored circles;
a drawing's may only turn it about Z, mirror it in its plane, scale it uniformly and move it, so
its arcs stay circular and its plane level, anything else is `unsupported`), WCS orientations row-major 3×3 rotations. A
reference to a missing tool, part or machine is `unknown_reference`; values a build does not
implement yet (STEP parts without the `step` feature, face and edge selections, stock from a
mesh) are
`unsupported`.
v1 rejects with `unsupported_axis_mode`: a tool axis other than `{"fixed": [0, 0, 1]}`,
rotary workholding, cylinder stock, cylindrical clearance, and a WCS orientation that tilts
the tool axis.

**Facing** (M0) flattens the stock top over the stock outline from `heights.top` to
`heights.bottom`: `stepover` (fraction of the effective diameter, 0 < s ≤ 1, default 0.6),
`pattern` (`zigzag` default, or `one_way`), `angle` (pass direction in degrees from +X,
default 0) and `overrun` (mm past the stock edge, default tool radius + 1 mm). Defaults of the
heights: `top` is the stock top (a lower `top` is an error, because the first level would cut
deeper than one step), `bottom` is the part top plus `allowance_z` (an explicit `bottom` below
the part top or the stock bottom is an error), `step_down` is a quarter of the effective
diameter and may not exceed the flute length. Levels are spread evenly and the last lands
exactly on `bottom`; the outer passes are flush with the stock edges. An overrun shorter than the
tool radius plunges into material and needs a centre-cutting tool.

**What a 2D job is verified against** (D30). The oracle judges every program against a closed
part mesh (oracle.md §1), and a drawing is not a solid. A setup's `verify_part` names a 3D part
(STL) of the finished shape, and when given it is what the oracle sees: modelled independently
of the strategies, it catches their mistakes, including a misread `side`. Without it the part is
derived from the drawing and the operations: the stock minus what each operation
removes down to its bottom (pocket and profile `inside`: their regions; profile `outside`:
everything outside them; profile `on`: a band of the tool diameter along the curves; drill: the
drawn circles; facing: everything above its bottom). That mesh is built by
`pathcraft-reference` (L4½, beside the oracle, an owner path; D36), which reads the job and the
drawing, never the strategies or the toolpaths. It has its own reading of the selection rules
(`reference::select`: which regions and curves an operation selects, even-odd nesting decided
exactly on curves with arcs, circle detection), so that a selection bug in `strategy::planar`
shows up as a disagreement instead of a cut and a reference wrong in the same way; the engine
test `the_reference_and_the_strategies_read_every_corpus_selection_alike` compares both readings
on every corpus drawing, for the operations' selections and for every curve and region. The
reading of `side` is still the job format's one meaning, shared by design, which is why a
supplied part takes precedence. The run says which part it judged against (a `verify_part` info diagnostic). The
derived part (`reference::derive`): arcs become polygons within 0.001 mm that
never enter the removed side, so a removal polygon holds everything the operation may cut (the
derived part can come out smaller than drawn, which shows as one-cell leftover warnings along
walls, never larger, which would be false gouges); the stock rectangle, cut into tiles of about
5 mm so that no triangle spans a large face (the oracle rasterises each over its bounding box),
is split by every removal polygon into faces, each face is left at the lowest bottom of the
operations that hold it, and
faces become top and bottom triangles with vertical walls between different heights. Every wall
side is split at each height meeting that vertex, so each mesh edge has exactly two triangles,
which the reference checks before the oracle does. Where faces left at different heights touch at a
single point, the sectors around it that material joins just below or above a height share a
copy of the vertex at that height, one copy per such sheet. Profile `on` removes a band built
from overlapping circumscribed pieces (a rectangle per segment, a circular sector outside every
turn, half discs at open ends), each a removal of its own. Allowances leave material the
derived part calls removed: leftover warnings, never missed gouges. **Tabs (D47; built):** the reference (`reference::tabs`) rebuilds each profile tab from the job's tab parameters and the placement rule below,
and hands the oracle one ignore region per tab: the exact shape the tab leaves (the slot over
the tab's span, minus the end discs the tool cuts on either side) with the tab's top, no
margin. The oracle excuses leftover inside it up to that top and nothing beside or above it
(oracle.md §2). To rebuild the tool-centre loop the reference may call `geom`'s offsetting for
tabs only (its one exception to the deny-list, owner decision): a shared offsetting bug could
at worst excuse leftover inside a tab-sized band, and ignore regions never touch a `block`
finding, so it cannot hide a gouge, rapid, limit or envelope error. An engine test compares
the reference's tab spans with the strategy's on every corpus job with tabs.

**Profile, pocket and drill** (M1, `job/1` extended under D27) read the curves of a 2D drawing
(DXF or SVG), so their part must be one and `heights.bottom` is required (a drawing has no depth
of its own); with several parts in the job, `geometry.part` names it. `geometry.select` is
`all`, `curves` (indices over every curve of the file, closed and open, in the order they start
in the file) or `regions` (indices over the regions the closed curves nest into, even-odd, in the
order of their outer curves). Profile: `side` `outside` (default: the regions are what remains,
so outer curves are cut outside and holes inside), `inside` (the regions are cut out) or `on`
(the tool centre follows the curves, the only side for open ones); `direction` `climb`
(default) or `conventional`; optional `tabs` (`count` per closed curve, `width` along it,
`height` above the bottom). Pocket: `stepover` (fraction, default 0.4), `pattern` `offset`
(default) or `zigzag` with its `angle`, `direction`. Drill: the centres of the full circles
among the selected curves, optionally only `diameters` within [min, max]; `cycle` `simple`,
`dwell { seconds }` or `peck { depth }` (G81/G82/G83 semantics); the R plane `clearance` mm
above the top (default 2). **Built:** the drill strategy writes the cycles as plain
moves, one chain per peck, each retracting fully to `safe_z` (strict rapid policy) and
descending at rapid only to 1 mm above the previous peck; a dwell is a `G4`. The IR's `Cycle`
item stays for dialects that opt in to canned cycles later. Selected curves that are not full
circles, circles outside `diameters` and holes smaller than the tool are reported; so is a hole more than
0.05 mm larger than the tool (`hole_larger_than_tool`, a warning with its centre, D48): a drill
cuts its own diameter, so such a hole comes out undersized and wants a matching drill or a
pocket. **Built: profile.**
The tool centre runs on the regions offset by the tool radius plus `allowance_xy` plus the wall
margin of 0.001 mm (outwards for
`outside`, inwards for `inside`), or on the curves for `on`; climb keeps the material that
remains on the right of the travel; closed loops start in the middle of their longest edge, never
on a corner. A region narrower than the tool is an `unreachable`
warning with its extent. Levels are even (default step a quarter of the diameter) and depth
first per loop; linking orders the loops. Tabs add a level at their top; below it each tab span
is skipped and every stretch between tabs is its own chain, entered beside a tab. **Tab
placement** (the rule the reference rebuilds, D47): on each closed tool-centre loop, linearised
within 0.002 mm (chords where the remaining material is outside an arc, tangent polygons where
it is inside, a convex corner of an outside profile: `geom::Polyline::linearize_avoiding`),
starting in the middle of its longest straight edge (the first on ties) and running in the cut
direction, with loop length L and n tabs, tab k is centred at (k + ½)·L/n and spans `width`
along the loop. **Arcs stay arcs** (`strategy::track`, M3.1): the linearised loop is only
measured (the start, the tab spans, the rooms for leads), and the chains follow the exact
loop, its arcs as `Chain` arcs that linking passes on as IR arcs and the posts write as G2/G3
(§6). Where a chain starts or ends on the linearised loop inside an arc (a loop's start on a
chord, a tab's end), it follows the linearised edges to the nearest point where they touch the
arc's circle (a chord's end, a tangent's tangent point) and runs on the arc from there, so the
tab spans are the reference's exactly, and a path never moves towards the material it must
leave, on the edges as on the arcs. Arcs with a radius below 0.05 mm or above 5 m (which the
posts would write as chords without knowing the material's side) stay linearised. Linking
chooses each level's entry (plunge, ramp or helix, §2); a plunge into material needs a tool
that cuts at its centre. **Built: pocket.**
The tool centre stays in the zone (the regions shrunk by the tool radius plus `allowance_xy`
plus the wall margin). The wall margin (`strategy::WALL_MARGIN`, 0.001 mm) is more than the
post's rounding to 0.001 mm can move a path (up to 0.0007 mm), so no posted coordinate cuts into
the part, even below the gouge tolerance; the material it leaves is far below `tol.leftover`.
`offset`: rings of the zone shrunk again by k·stepover (with their arcs, entered as profile loops
are where a ring starts inside an arc), cut from the deepest outwards in one chain
per level, each ring joined to the nearest point of the next ring out (a straight move that
stays in the zone, because along the shortest path to a level set of the boundary distance
that distance never drops below the level). `zigzag`: scan lines at `angle`, joined where the
connector stays inside, then the zone's boundary as the finishing pass. Every link and
connector is checked against the zone's edges; one that would cross them ends the chain
instead. With a helix entry, a path that starts with less room than 2r (zigzag passes start on
the zone's edge) gets an entry point in front: the nearest grid point of the zone with that room
that a straight move inside the zone reaches (closed rings are turned to start where it is
nearest); where none exists, linking reports it. Regions are depth first; linking orders them. **Built: unreachable material.** A
round tool of radius r inside a region reaches its opening, (T ⊖ r) ⊕ r, and working around it
leaves its closing, (T ⊕ r) ⊖ r (T: the region with the allowance applied). Pocket and inside
profile report every piece of T minus the opening, outside profile every piece of the closing
minus T, larger than 0.1 mm², as an `unreachable` warning with its area and a point in it; a
region too narrow for the tool at all is one warning on its own.

**The 3D operations** (M3.10, `job/1` extended under D27): `zlevel`, `waterline` and
`dropcutter` machine a 3D part (STL, STEP or 3MF; a drawing is `unsupported` at
`geometry/part`, and with several parts `geometry.part` names it), the whole of it
(`geometry.select` `all`). `job.run` imports the part, moves its mesh into the workpiece frame
(minus the WCS origin; a rotated workpiece frame is not implemented), once per part for every
operation of the setup (`Context::solid`, shared), and plans the strategy on it; the oracle
judges the setup against the same mesh (D30: an operations' one 3D part is the verification
part). The CLI and MCP reach them as every other kind: an operation in the job (`op.add`,
`op.update`, `job.edit`) and `job.run`; they have no command of their own. Their fields and
defaults are the strategies' parameters:

* `zlevel`: `stepover` (a fraction of the effective diameter as for pockets, above 0 and at
  most 0.5, default 0.4), `pattern` (`offset` default, or `zigzag`), `angle` (default 0),
  `direction` (`climb` default). Heights as below.
* `waterline`: `direction` (`climb` default), `flat_levels` (default true), `slope` (below).
* `dropcutter`: `stepover` (**in mm**, required, above 0 and at most the effective diameter),
  `angle` (default 0), `pattern` (`zigzag` default, or `one_way`), `slope` (below). The
  boundary is the stock's; `heights.top` and `step_down` are errors.

**Stepover units.** A stepover is a fraction of the effective diameter where it sets how much
of the tool a clearing pass engages (facing, pocket, zlevel), and a length in mm where it sets
the scallop a finishing pass leaves (dropcutter: `R − √(R² − (s/2)²)` for a ball, a length, and
the M3 criterion's "stepover 1.0 mm"). The schema's descriptions and the UI's labels ("Stepover
(fraction of diameter)", "Stepover (mm)") say which; a raster stepover above the tool's diameter
is an error that says it is in mm.

**Slope regions** (D53, `strategy::slope`). `slope: { min_deg, max_deg }` (each optional, 0 to
90, defaults 0 and 90, at least one given) limits a raster or a waterline to where the part has
that slope, so that a raster finishes the shallow part and a waterline the steep rest (the
usual split, and the M3 hemisphere criterion's job: raster up to 45°, waterline from 45°). A
facet's slope is the angle between its outward normal and the tool axis; facets turned down
are in no range (a cutter dropped along +Z touches only the upper envelope, which upward and
vertical facets make up). A cutter position belongs to the region when its *footprint*, the
disc of the cutter's radius (grown by the radial allowance) about its axis, covers a point of a
facet in the range (a BVH of those facets, the distance in the plane to each triangle). This
is conservative: the cutter touches the part only inside its footprint, so every position whose
contact lies on a facet in the range is kept, and an operation keeps every cut it would make on
those facets. Two operations whose ranges meet (`max_deg` 45 and `min_deg` 45) therefore
overlap: a position whose footprint covers facets of both kinds is in both, so along the
dividing slope both cut a band up to a cutter diameter wide, and at the foot of a steep wall
rising from a floor the raster also rides up the wall as long as its footprint holds the floor.
The raster samples its passes only where the region holds (the edges found by bisection to
0.002 mm, as at the edge of the part's contact; no `off_part` warning for them), while the
refinement of each move between two samples consults the surface alone, so a move stays on the
surface wherever it runs. A waterline keeps each loop whole where all its vertices lie in the
region, drops it where none does, and otherwise keeps every run of vertices inside with the
vertex before and after it, as open chains in the loop's direction, each with its exit up the
axis. A range no facet lies in is `nothing_to_cut` at `slope`.

**What a 3D operation declares.** The oracle's `scallop_max` (oracle.md §3: "from the
operation") is, for the setup, the largest an enabled operation declares, at least the default
0.01 mm: a raster's cusp on a flat floor at its stepover (a ball: `R − √(R² − (s/2)²)`; a
bull-nose: its corner circles' where the flats no longer overlap; a flat end mill: none), a
waterline's on a vertical wall at its step-down (a ball's; the straight side of a flat or
bull-nose end mill leaves none). Z-level roughing declares none. Slopes leave more (the effective
stepover `s / cos θ`), which is what the coverage metric measures.

**Feeds of 3D chains.** Linking feeds a chain at the cut feed, and a 3D pass moves steeply: up a
wall a raster asks the Z axis for more than its `max_feed`, down the axis (a lift over a wall)
for more than `max_plunge`, which the oracle and the post refuse. The machine would only run
slower (a controller scales a move's feed down until every axis is within its rate), so after
linking `linking::limit_feeds` lowers each feed move that would exceed a linear axis's
`max_feed` (its share of the move times the feed), or as a descent along the axis
`max_plunge`, to the most the limits allow, less 0.13 mm/min for the posts' feed rounding. The
shares are bounded over every rounding of the move's ends the posts make (up to 0.0013 mm per
coordinate: inch at 4 decimals), and a move along one coordinate keeps its share of exactly 1,
so a feed at the limit is not lowered. Every lowered operation gets the info `feed_limited`
with the count, the limits that set it and the slowest feed. A lower feed is never less safe,
and nothing else changes: the oracle and the post still check every written feed. The other
choice, an error whenever a move would exceed a limit, would force every 3D job's cut feed down
to the Z axis's limit on all its moves, level ones included.

**Z-level roughing** (`strategy::zlevel`, M3.9; the `zlevel` operation kind). **Built.** The part is cleared level by level
from the top: levels spread evenly from `heights.top` (default the stock top; a lower one is an
error) to `bottom` (default the part's lowest point, never below the stock bottom), at most
`step_down` apart (default a quarter of the diameter, at most the flute length), plus one level
at every horizontal face's height plus `allowance_z`, so floors keep exactly the allowance; top
down, in that order (`reorder` off), each level's paths nearest first. At a level with its tip
at z the tool centre stays `radius + allowance_xy + WALL_MARGIN` (in the plane) from every
point of the part above `z − allowance_z − WALL_MARGIN`: the region it clears is the stock
outline minus the projection of the part from there up, not only the section, so the tool never
reaches under an overhang. Every part point is then that far beside the tool or that far below
its tip, so the tool keeps at least the smaller allowance from the part everywhere and
`allowance_z` above every surface within its footprint grown by `allowance_xy`. That
projection is the union of the triangles clipped to z ≥ h (a closed mesh's surface above h
projects onto its solid above h, whichever way the triangles face), worked out level by level
from the previous level's material: the planar arrangement (`geom::arrange`) of the previous
material, the slab's clipped triangles and the section at h, faces labelled at a point inside
them. The section is the plane–mesh slice (`zlevel::slice`): one segment per crossed triangle,
chained through shared edges by vertex index, a vertex on the plane counting as below it, so the
section at a floor's height is the outline of its walls; a mesh edge that is not shared by
exactly two triangles is an error at `geometry/part` with its location. The stock outline is
grown by the tool radius, the allowance and the margin (with rounded corners), so the outermost
pass runs on the stock edge and the corners of the grown outline are never reported. Each
level's material is pocketed with the M1 pocket's paths (`pocket::clear`, its `stepover`,
`pattern`, `angle` and `direction`, stepover at most 0.5 so the innermost ring leaves no island);
material narrower than the tool is reported as for pockets (opening minus target, pieces inside
the stock), the pieces near each other on any level as one `unreachable` warning with its
point and its range of levels. A chain's `material_top` is measured: around its start, the
lowest any earlier level's cutter reached (its tip plus its profile at the point's distance from
that level's path, arcs as chords within 0.002 mm), so a rapid descent stops above material a
level left. Ball and bull-nose end mills plan the flat end mill's paths (the cylinder of the
radius holds them) and leave more material, their corner radius at the foot of walls and floor
scallops, which an info (`rounded_cutter`) states; the oracle judges them from M3.3. Roughing
deeper than the flute length needs a shank no wider than the cut (else `unsupported`), and the
stock top within the stickout (the holder). Selections other than `all` are `unsupported`.

**Waterline finishing** (`strategy::waterline`, M3.8; the `waterline` operation kind).
**Built.** At each level the tool runs the
closed loops of the cutter-location surface at that height: the boundary of the tip positions
where the drop-cutter ("Spatial index and drop-cutter" below) lies above the level. Levels run
from one step below `heights.top` (default the part's top, at most the stock top) to `bottom`
(default the part's lowest point, at least the stock bottom), at most `step_down` apart (default
a quarter of the diameter), top down; with `flat_levels` (default on) every upward horizontal
face adds a level at its height plus `allowance_z`, so the loops at the foot of the walls rising
from a floor keep exactly the allowance above it. Levels at or above the stock top are left out.
The allowance grows the cutter by a ball of the smaller of `allowance_xy` and `allowance_z` and a
vertical cylinder of the rest, which keeps every supported shape a flat, ball or bull-nose end
mill (a flat end mill grows into a bull-nose), its tip `allowance_z` lower; the tool then keeps at
least the smaller allowance from the part, `allowance_xy` beside walls and `allowance_z` above
floors. Three cutters of that shape fix the margins: the *base* (the grown tool), the *check*
cutter (the base grown by `WALL_MARGIN` in the plane, its tip `Z_MARGIN` = 0.0005 mm lower,
which covers every position the posts' rounding to 0.001 mm can move a point to) and the
*vertex* cutter (the check cutter grown by another `WALL_MARGIN`).

The loops come from a CL-net (S. C. Park, CAD 35(1), 2003): the base cutter's heights on a grid
of a quarter of the tool radius (at least 0.01 mm; a stock that would need more than 4 M nodes
gets a coarser grid and an info), computed once for every level. At each level marching squares
joins the grid edges whose ends lie on either side of the level into loops (a saddle is decided
by its cell's centre); each crossing is located on its edge (Illinois regula falsi), moved off the
boundary along its normal there (the horizontal direction from the contact point to the tool
axis) by twice the margin, and kept where the vertex cutter is free. Every straight move between
two vertices is then checked with the check cutter (`DropCutter::above_along`), and a move that
may touch the part is split at a new vertex beside the boundary until none does; any two vertices
closer than the margin pass, which bounds the splitting. So every move keeps the tool, at any
rounded position, out of the part grown by the allowance, by construction rather than by
sampling, and each loop lies 0.001–0.002 mm (in the plane) outside the exact contour, plus what
the lowered tip moves it on a slope. On the hemisphere R25 (256 × 64 facets, which lie up to
0.004 mm inside the sphere) the loops of a ball R3 and of a flat end mill R3 at 10 levels lie
within 0.0019 and 0.0020 mm of the analytic circles (the ball's centre on the sphere of radius
28; the section's circle grown by 3), over their vertices and the moves between them.

Loops run with the part on the right of the travel (`direction` `climb`, default) or on the left
(`conventional`), nearest first per level, each entered at its vertex nearest to where the
previous one ended; a loop whose tool never overlaps the stock is left out. Every chain ends with
its *exit*, a feed straight up to the stock top (linking feeds a chain's move up along the axis at
the plunge feed): the material a loop leaves above it (between levels, or what a roughing left)
is not known to the strategy, and a rapid must touch none, which the oracle checks with the
cylinder of the cutter's radius. So only a lead-in gets room, arc and line, measured exactly (the
quarter disc that holds every lead-in arc up to a radius is clear when its boundary is and no
mesh vertex above the level lies in it); a lead-out and a helix have none. Where the part rises
above a level over less than the grid spacing (a peak the grid's nodes miss: a ball R3 on a grid
of 0.75 mm sees whatever rises more than about 0.2 mm), that level has no loop there, and an info
(`small_feature`) gives the place; the levels below cut it. Free space narrower than the grid
spacing (a cavity the tool fits with less play) can get no loop either, without a diagnostic yet
(roadmap, "Open"). A ball R3 plans the hemisphere's 10 levels on its 33 000 triangles in about
6 s on one core, a flat end mill in 2 s; the drop-cutter queries take most of it. Selections other
than `all` are `unsupported`; the shank and stickout rules are those of Z-level roughing.

**Drop-cutter raster finishing** (`strategy::dropcutter`, M3.7; the `dropcutter` operation
kind). **Built.** Parallel passes at `angle` (degrees from +X), spread evenly
across the boundary at most `stepover` mm apart (above 0, at most the diameter), the outermost
on its extremes. The boundary is where the tool centre may go: by default the stock's top
outline grown by the cutter's radius (and the radial allowance; rounded corners), so the cutter
reaches every point of the stock top whatever the slope there (on a slope it touches the part
uphill of its centre: with the centre held to the outline, a strip along a sloping edge stays
uncut); or regions in the workpiece XY (their union, each with its holes, clipped by the
even-odd crossing rule). `zigzag` alternates the passes and joins each to the next along the
boundary where that straight move stays inside it and on the part; `one_way` cuts every pass in
the same direction; linking keeps the order (`reorder` off). Along a pass the tip rides on the
cutter-location surface of `DropCutter` (§3, "Spatial index and drop-cutter"; +Z only, any other
axis is `unsupported_axis_mode`; flat, ball and bull-nose). Samples lie at most
`2·√(2·R·e − e²)` apart, for a rounded cutter also at most `√(8·r·e)` (the chord of its corner
circle with sag e), with e = `CHORD_TOL` = 0.002 mm, and at most 0.5 mm: a part feature the
cutter reaches at neither of two neighbouring samples then lies at least R − e from the move
between them and enters the cutter's side by at most e. Each straight move between samples
must stay on or above the surface: it is accepted when the drop of the cutter widened by half
the move (its profile moved out by h, an upper bound of the surface along the move) lies within
e of its lower end, or when the surface at its mid-point and quarter points lies within e/2 of
it, above or below (on a concave stretch the deviation is then at most e everywhere; a
mid-point far below the chord is a jump at a wall, which only splitting finds). Otherwise the
move is split at its mid-point, down to 0.002 mm, where a move that still fails (the rim
reaching a wall) becomes a lift over the bound: up, level, down. Points within 1e-6 mm of the
move through their neighbours are merged. Measured over walls, a needle and a faceted dome for
the three cutters at two angles, no move dips more than 0.0015 mm below the surface (16 samples
per move, test `every_move_stays_on_or_above_the_cutter_location_surface`). **Allowance:** the
cutter is grown by `allowance_xy` in every direction (its Minkowski sum with a ball: a ball
stays a ball, a bull-nose grows its corner, a flat end mill becomes a bull-nose with that
corner) and the tip rides `allowance_z` above the grown cutter's lowest point. Equal allowances
keep exactly that distance from the part in every direction (a true offset; raising the drop
height alone would leave a·cos θ on a slope of θ and nothing beside a wall); different ones
keep at least the smaller, exactly `allowance_z` above a floor and `allowance_xy` beside a wall.
**Contact:** where no part lies within the cutter's radius the pass ends at the last point with
contact (bisection to 0.002 mm) and starts again at the next; those stretches are one
`off_part` warning with their count, length and the first of them. Below `heights.bottom`
(default the stock bottom) the tip rides on it (info `held_at_bottom`); `top` and `step_down`
are errors, selections other than `all` are `unsupported`. Each chain's `material_top` is the
stock top (a finishing pass cannot know what earlier operations left), so the rapid descent
stops 1 mm above it and the tool plunges onto the surface; each chain ends with a feed move
straight up to the stock top, because a rapid retract from the surface would sweep the cutter's
cylinder (as the oracle judges rapids) through the material its own profile leaves around it
and through passes not cut yet; chains have no waste side and no
lead or helix room, so linking refuses leads and helices, and a ramp along a chain that rises
within the ramp's reach. Caps: 10⁵ passes, 2·10⁷ drop-cutter queries (`too_large`). End to end
through the oracle (`crates/engine/src/dropcutter_tests.rs`):
a ball R3 at stepover 1.0 over the top of the hemisphere R25 (stock 9 × 11 mm) passes with 0
gouges, coverage 100 % within the flat floor's scallop (0.042 mm) + tol, and the measured
scallop near the top 0.0350 mm in the band [0.0308, 0.0377] of oracle.md §3 (`e` there: the
moves lie up to 0.0024 mm below the ideal passes, chords and the mesh's 0.5 mm facets). Over the
whole hemisphere on its 60 × 60 mm block (an ignored test, about 9 minutes): 0 gouges, the
scallop near the top 0.0349 mm in [0.0307, 0.0376], coverage 81.4 % within that scallop + tol,
the rest on the flanks that slope across the passes, where the scallop grows with the effective
stepover s / cos θ (up to 5 mm on the near-vertical flank).

Rules:

* Unknown fields are an error (`#[serde(deny_unknown_fields)]`), which follows from golden rule 2.
* **Input formats and units.** v1 reads STL (M0, in `mesh`), DXF and SVG (M1), STEP and 3MF
  (M3); Gerber and Excellon follow in v1.x. Every part has an explicit `units_in_file` (default mm),
  and import converts to mm at the boundary (D2). Import always reports the part's bounding box
  as a diagnostic. A DXF or SVG whose units cannot be determined (no `$INSUNITS`, ambiguous SVG
  user units) is an error, never a guess. STL carries no units at all: an inch file read as mm
  gives a part 25.4× too small that the oracle would verify against faithfully, so the unit must
  be stated, and the bounding box lets the user see a wrong one.
* **Built: DXF.** ASCII DXF only. The model-space `LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`
  and 2D `POLYLINE` entities become closed loops and open curves (polylines with arcs, in mm, in
  file order); loose pieces are chained at their endpoints within 1e-4 mm. `$INSUNITS` must say
  inches (1) or millimetres (4) and agree with `units_in_file`. Annotations (`TEXT`,
  `DIMENSION`, `HATCH`, …) and paper space are ignored with a warning; any other entity
  (`SPLINE`, `ELLIPSE`, `INSERT`, …), a tilted object plane, a fitted or 3D polyline and binary
  DXF are errors. Z values are ignored with a warning: depths come from the operation. Building
  regions from the loops (nesting, crossings) belongs to the boolean operations in `geom`.
* **Built: SVG.** The root `width` and `height` must be in mm, cm or in (the unit family
  agreeing with `units_in_file`) with a `viewBox` of the same scale on both axes; pixel or
  unit-less sizes and a missing `viewBox` are errors, because exporters disagree on pixels per
  inch. y is flipped so the part reads as on screen. `path` (all commands), `rect` (rounded
  corners), `circle`, `ellipse`, `line`, `polyline` and `polygon` under `g`/`a` with `transform`s
  become the same loops and curves as DXF; circular arcs under a similarity transform stay exact
  arcs, Béziers, ellipses and skewed arcs become chords within 0.001 mm (with a warning).
  `text`, `image`, `display: none` and shapes inside `defs` and other undrawn containers are
  ignored with a warning; `use`, nested `svg` and units on shape attributes are errors. XML is
  read with `roxmltree` (no DTDs), after a linear scan rejects element nesting deeper than 64:
  our own bound on hostile input, kept although the parser no longer recurses per level
  (roxmltree 0.21.2).
* **Built: 3MF** (`import::threemf`, 3MF Core Specification 1.4). The package is a ZIP, read by
  a bounded reader of PathCraft's own on `miniz_oxide`: stored and Deflate entries, Zip64, the
  CRC-32 checked, at most 10 000 entries, 512 MiB per entry and 1 GiB in all uncompressed, and
  above 1 MiB no more than 256 times the compressed size (zip bombs). `_rels/.rels` names the 3D
  model part (the StartPart relationship), whose content type `[Content_Types].xml` must
  confirm. The build becomes one mesh: each item's object, a `mesh` of type `model` or
  `components` placed by their transforms (nested at most 32 deep; a cycle is an error), placed
  by the item's transform and converted from the model's `unit` (micron to meter) to mm. The
  unit's family must agree with `units_in_file` as for SVG (metric with mm, inch and foot with
  inch). Every mesh must be closed, edge-manifold and consistently oriented (the spec's §4.1),
  else the import fails; a mirroring transform reverses its triangles (D43). Placed meshes keep
  their own vertices, so touching ones stay manifold, and are not united: where two bounding
  boxes overlap, a warning says so. Materials and colours are ignored with an info, support
  objects are left out with a warning, and elements from namespaces PathCraft does not read are
  ignored with an info (the spec's §2.3.3.1); beam lattices, slices, objects in other model
  parts (the production extension's `path`), surface objects and any extension the model
  requires but PathCraft does not read are errors. The XML is read as for SVG (no DTDs, nesting
  at most 32), vertex and triangle counts are capped at 10 million each, and coordinates
  beyond 10^6 mm are errors. Being bytes in, it runs in the browser build too.
* **STEP import** uses `truck-stepio` pinned to a git revision (its last release is from 2024),
  behind a `step` feature that is native-only in v1; the browser build reads STL and 3MF. truck is
  Apache-2.0 only, which `ATTRIBUTION.md` marks (AGENTS.md rule 5). truck parses the file and
  builds the solid's B-rep; PathCraft tessellates the faces itself (D52). A wrong mesh is as
  dangerous as a wrong unit, because the oracle verifies faithfully against it, and truck has been
  seen to drop edges while still returning success. So every import is validated, and any failure
  is an error that suggests exporting STL or 3MF:
  * truck's B-rep has every face, edge and vertex of the file, in the file's loops;
  * every face the file declares (`ADVANCED_FACE`) appears in the tessellated mesh;
  * the mesh is closed (watertight and manifold);
  * the bounding box of the STEP geometry and of the mesh agree within tolerance;
  * a panic inside truck is caught with `catch_unwind` at the import boundary, the one documented
    place where PathCraft catches a dependency's panic (it cannot be caught on wasm, hence
    native-only).

  The STEP files it is tested on are real CAD exports from the corpus repository (docs/workflow.md,
  "Corpus files", D50), never committed here; its unit tests use small files generated in
  code.
* **Built: STEP** (`import::step`, M3.5, M3.13). truck is pinned to revision `88ed005249e5` (2026-09-28)
  of `ricosjp/truck`; the `step` feature of `pathcraft-import` and `pathcraft-engine` is off by
  default, the desktop app and the CLI turn it on, and `cargo xtask layers` keeps it out of the
  wasm build (a crate's `native_features`). A build without it answers a STEP part with
  `unsupported` and the advice to export STL or 3MF. `part.import` reads `.step` and `.stp`
  (extensions in any case, `engine::commands::part::part_format`) and reports the format a part
  entry names, `step` for both, which the desktop app copies into the job; `job.run` reads `"format": "step"` parts like STL ones (also as `verify_part`), and the oracle's
  report states the tessellation tolerance.
  * Before truck runs, a linear scan splits the file into statements outside strings and
    comments, caps its size (256 MiB), its statements (5 M) and the nesting of parentheses (32),
    and truck's parser (ruststep) reads one entity instance at a time. An instance it cannot read
    (it rejects the empty lists of AP242's tessellated PMI) is skipped with a warning when the
    solid does not use it, and is an error when it does.
  * PathCraft reads the solid itself, independently of truck: the `MANIFOLD_SOLID_BREP`s (one part:
    all in one representation; assemblies, `BREP_WITH_VOIDS`, faceted and tessellated models are
    errors), the faces of their `CLOSED_SHELL`, and every instance they reach, which must exist,
    hold finite numbers and non-zero directions, form no cycle and be at most 64 references deep
    (truck recurses along them and loops on an infinite coordinate). `ADVANCED_FACE`s outside the
    solid (supplemental or PMI surfaces) are named in a warning.
  * Units come from the file: the length unit in the context of the solid's representation, an
    SI metre with any prefix (metric) or a conversion-based unit of 25.4 or 304.8 mm (inch-based).
    It must agree with the part's `units_in_file`, like DXF; a missing or other unit is an error.
  * truck builds the B-rep (`to_compressed_solid`); PathCraft reads the same topology from the
    file (faces in shell order, their loops, oriented edges and vertices, vertex loops; each
    edge loop must connect head to tail) and requires truck's to be identical, vertex for vertex
    and edge for edge (truck drops an edge whose curve it cannot convert and renumbers the rest;
    a dropped face is `FacesMissing`, any other difference names the entity). The mesh is then
    PathCraft's alone: it evaluates the file's curves and surfaces itself (lines, circles,
    ellipses, polylines, B-spline and NURBS curves with knots, also uniform, quasi-uniform and
    Bézier, and the 3D curve of surface and seam curves and the basis of trimmed curves; planes,
    cylinders, cones, spheres, tori, B-spline and NURBS surfaces, surfaces of revolution and of
    linear extrusion, with the parameterisations of ISO 10303-42), in `geom::m` arithmetic. A
    cone's semi-angle is in the file's plane angle unit (radian or degree, snapped to π/180
    within 1e-6); a cone in a file without one is an error.
  * Tessellation within **0.01 mm** (`TOLERANCE_MM`; equal to the oracle's gouge limit, so the
    mesh's own error stays within what verification judges anyway). Every edge is sampled once
    from its start to its end vertex, its parameter range found by inverting the vertices on its
    curve (closed curves and edges handled; a vertex more than 0.05 mm off its curve is an error),
    in steps whose chord error `M h² / 8` (`M` bounding `|C''|`: exact for conics, sampled per
    knot span with a margin of 1.5 for B-splines) is within half the tolerance and that turn at
    most 45° on a circle. Both faces that use an edge take exactly its samples, which closes the
    shell by construction. Each face maps its boundary samples into its surface's parameters
    (closed form for the elementary surfaces, Newton's method from a grid otherwise; a sample
    more than 0.05 mm off the surface is an error), continuous across a periodic seam; at a pole
    (a sphere's, a cone's apex, a collapsed B-spline row) the free parameter is taken from the
    neighbouring samples and the pole becomes a stretch of the pole line, every point of it the
    pole. Loops that close in the parameter domain are an outer boundary and holes; a face that
    goes round a closed surface (two loops round it, or one and a pole on the face's side of it,
    from the loop's orientation; on a torus the orientation also picks which of the two strips)
    is cut open along a straight line in the other parameter, whose two sides share their points.
    A face's segment whose bound (below) exceeds half the tolerance, or that turns more than an
    eighth of a period, asks for finer samples on its edge; both faces then get them (at most 12
    rounds). The face's domain is triangulated by a constrained Delaunay triangulation (exact
    orientation predicates; constraints inserted by flipping the edges they cross; inside and
    outside by the parity of the constraints crossed) that keeps every boundary sample and
    segment, and refined by splitting interior edges at their midpoints until every triangle's
    bound `(A Δu² + 2 C Δu Δv + B Δv²) / 8` is within the tolerance (`A`, `B`, `C` bounding
    `|Suu|`, `|Svv|`, `|Suv|` over the triangle's parameter box: closed form for planes,
    cylinders, cones, spheres and tori, sampled on a 16 × 16 grid with a margin of 1.5
    otherwise). A sliver that no split can enter is kept only if its distance from the surface,
    sampled at 28 points, is within the tolerance. Points within 1e-6 mm are one vertex, in
    first-appearance order; triangles that collapse (at a pole) are dropped. Faces, control
    points, edge samples, triangles (20 M) and the reference depth are capped, and the
    tessellation counts its steps (evaluations, Newton iterations, triangulation and refinement
    steps) against a budget of 400 M (`Limits::max_work`, a deterministic bound on its time;
    §11 forbids wall-clock time below L6): the corpus's largest file takes 32 M.
  * Validation, in this order: truck converted every face of the shell and PathCraft meshed each
    with at least one triangle (`FacesMissing` names the first missing face when it can); each shell's
    mesh uses every edge exactly once in each direction and encloses a positive volume; the mesh
    holds every B-rep vertex, and lies within the bound of the solid's edges (a line: its
    vertices; a circle or ellipse: its box; B-splines and polylines: their points) and of its
    curved surfaces (sphere, torus, B-spline and NURBS control points, surfaces of revolution),
    within 0.01 mm. Planes, cylinders, cones and extrusions add nothing to the bound: they are
    ruled, so a face's extremes lie on its edges. A surface or curve the bound cannot handle is
    an error.
  * truck evaluates circles, spheres and tori with `std` transcendental functions while it
    converts the file. The owner accepted this for v1, with the unmaintained `cgmath` and
    `proc-macro-error` truck brings (D51), to be evaluated again later (roadmap, "Open"). None of
    truck's float results reaches the mesh: PathCraft compares truck's topology and the vertex
    coordinates it copied with its own reading, and computes every point of the mesh itself, so
    a STEP part's mesh is the same on every platform. Goldens still use parts generated in code.
  * On the 33 NIST files of the corpus (D50), 31 import (truck's own tessellation passed for 9):
    the two errors are `nist_ftc_08_asme1_ap242-e1-tg.stp`, a tessellated-only AP242 model with
    no B-rep, and `nist_ftc_08_asme1_rc.stp`, whose circles truck cannot convert (their placement
    axis is not a unit vector and has no reference direction: "Failed to convert Circle"), so
    truck's B-rep drops 34 edges; PathCraft's own reading meshes it. Each file takes 0.1–4 s in
    an optimised build (truck needed more than five minutes on `nist_ftc_08_asme1_rc.stp`); the
    meshes have 8 k to 1.3 M triangles.
* **Rapid policy: strict.** XY rapids happen only at or above `safe_z`, whose default is the highest
  of stock top and fixture tops plus 5 mm (clamps often stand above the stock). Every G0 moves either
  only along the tool axis (a retract, or a descent that stops 1.0 mm above the simulated stock) or
  only across it at `safe_z`, never both: some controllers move each axis independently during G0
  ("dog-leg", [oracle.md](oracle.md) §2), and a single-axis or constant-height rapid cannot dog-leg
  into anything. `retract: KeepDown` links are feed moves (G1, up to the machine's `max_cut` feed)
  inside the already-cleared region, which the oracle checks like any cut. Rapids are the one move a
  machine makes at full speed without thought, so their rule must be the simplest to verify.
  Clearance-based rapids (closer than `safe_z` over cleared stock) are a later opt-in mode that needs
  its own owner decision.
* Every parameter has a documented default in its schema. Defaults are part of the file-format
  version, so changing one is a format change.
* **Multi-axis fields are part of schema 1.** `tool_axis`, `workholding`, `clearance`, fixture
  `frame` and rotary joints exist from the first file version, with defaults `Fixed(+Z)`,
  `Table`, `Plane` and `Workpiece`. A build that reads a value it cannot machine returns
  `unsupported_axis_mode` with the JSON pointer. 4-axis support then adds behaviour, not a
  file-format migration.
* `Operation.kind` is a closed, tagged enum. A new strategy adds a variant and a module, and
  touches nothing else; the variant extends `pathcraft.job/1` (D27).
* Part geometry is referenced by path + sha256. A mismatched hash (`part_changed`) is a warning
  when reading and an error when generating or running a job.

### Tool (`pathcraft-tool`, L0)

```text
Tool { id, number: u32 (T word), name,
       cutter: Flat{d} | Ball{d} | Bull{d, r} | VBit{d, angle, tip_d} | Drill{d, point_angle}
             | Chamfer{d, angle, tip_d} | Engraver{d, angle, tip_d},
       measured_d: Option<f64>,                          # measured cutting diameter; replaces d when set
       flute_length, shank_d, stickout, gauge_length, flutes, center_cutting: bool,
       max_ramp_angle: Option<f64>,                      # degrees; None: 90 if center_cutting, else 0
                                                         # (checked by the oracle, oracle.md §2)
                                                         # gauge_length: spindle nose to tip; head-side
                                                         # rotary kinematics need it
       holder: [HolderSection { z0, z1, d0, d1 }],       # collision seam, unused in v1 checks except clearance
       presets: [FeedPreset { material, rpm, cut, plunge, step_down, step_over }] }
```

`pathcraft-tool` holds the physical data (`Tool` without `id` and `presets`). The job model's
tool-library entry adds those two, because a preset names a job `material` and L0 cannot depend
on L1. **Built:** `Flat`, `Ball` and `Bull` (M0.2, M3.2), written `{"kind": "flat", "d": 6}`,
`{"kind": "ball", "d": 6}` and `{"kind": "bull", "d": 6, "r": 1}`. A bull-nose's corner radius
`r` lies strictly between 0 and d/2; validation sends r = d/2 to `ball` and r = 0 to `flat`, so
each shape has one spelling. V-bit, drill, chamfer and engraver come with the strategies and
oracle checks that use them (M5).

`Cutter::profile(ρ) -> Option<z>` gives the height of the cutter's lower envelope above the tip
at radial distance ρ: 0 for a flat end mill; R − √(R² − ρ²) for a ball (R = d/2); 0 out to
R − r and then r − √(r² − (ρ − (R − r))²) for a bull-nose; `None` beyond R, below 0, for NaN
and for a shape that is none. Every strategy and the simulator reason with this one function
(the oracle re-implements its own copy).

Each operation decides which cutters it takes and refuses the others with `unsupported` at its
`tool`, naming the cutter and the operation (golden rule 2). Facing, profile, pocket and drill
take flat end mills only: they plan a flat floor at the tip's height and a vertical wall at the
tool's radius, and a rounded tip would leave scallops between facing passes, a fillet at the
foot of every wall and a rounded hole bottom short of the drill depth, all reported as cut. The
3D operations (M3.7–M3.9) take all three. The oracle simulates all three (M3.3, §8).

`measured_d` is PathCraft's answer to controller wear compensation. To hold a dimension as the
tool wears, the operator measures the cutter, enters the value and re-posts. Strategies, post and
oracle all use the same effective diameter, so the verified path is the cut path. A measured
diameter keeps a bull-nose's corner radius: it is measured across the side, where wear and
runout show, and says nothing about the separately ground corner, so the nominal `r` stays the
best known value and the flat bottom absorbs the difference (scaling `r` would model a corner
change nobody measured); it must stay above 2r. PathCraft never
emits G41/G42 (§6), because then the controller would offset the path by a radius from its own
tool table that the oracle never sees.

### Spatial index and drop-cutter (`pathcraft-mesh`, L0)

**Built (M3.6).** `Bvh::new(&mesh)` copies a mesh's triangles into a bounding volume hierarchy
built top-down by median split (Ericson, "Real-Time Collision Detection", 2005, ch. 6). The
build is a pure function of the mesh: triangles are ordered by centroid coordinate and then
index, and each leaf (at most 4 triangles) lists its own in index order. The depth stays at
⌈log₂(n / 4)⌉ + 1, and `MAX_DEPTH` (64) is checked anyway. Two caps are errors (`too_large`):
`BvhLimits::max_triangles` (the STL import's 20 million by default) and coordinates beyond
±`MAX_COORD` (10⁹ mm, which keeps every square the drop-cutter forms finite).
`for_each_in_xy` and `triangles_in_xy` answer XY-range queries in leaf order. `ray_hit(origin,
dir)` (M2b.6, the 3D view's picking) gives the first triangle a ray meets from either side, by
the slab test on the boxes and Möller–Trumbore on the triangles, with branch and bound: the
smallest `t`, ties to the lowest triangle index, so it equals a linear scan; zero-area triangles
are never met, and a ray with a non-finite or zero direction, or beyond `MAX_COORD`, meets
nothing.

`DropCutter::new(&bvh, &cutter, axis)` checks the cutter (a finite diameter above 0, a
bull-nose corner 0 < r < d/2) and the axis. The cutter drops along its axis; v1 implements
+Z, and every other axis is `unsupported_axis_mode`. Queries and results are 3D points, so an
indexed axis needs no new interface. `drop_at(p)` gives the lowest tip on the drop line through
`p` at which the cutter touches the mesh without penetrating it, as a
`Contact { tip, point, triangle, kind }`, where `kind` is `Vertex(k)`, `Edge(k)` or `Facet`. It
gives `None` when no triangle lies within the cutter's radius; that is the strategy's case to
report. `drop_many` answers a slice of points in order, on one thread, since L0 builds for wasm
(§11). A NaN, infinite or out-of-range point is an error that names its index.

The method is the inverse tool offset (Choi and Jerard, "Sculptured Surface Machining", 1998).
The tip height is the largest `z − profile(ρ)` over the mesh points within the cutter's disc.
On a triangle this function is concave, because every supported cutter is convex. So its
maximum is the facet contact if that lies inside the triangle, and otherwise lies on an edge or
at a corner:

* facet: a closed form from the normal;
* corner: the profile;
* edge, flat and ball: closed forms;
* edge, bull-nose: golden-section search with an upper bound from concavity. The returned
  height lies at most `EDGE_SOLVE_TOL` = 10⁻⁷ mm above the exact contact, never below it.

The search walks the BVH by branch and bound: a node is skipped when its top lies below the best
height so far. The result, with ties broken by lowest triangle index and then by vertex, edge,
facet, equals a linear scan's bit for bit.

Measured in the tests, on 10⁴ random points over five meshes (flat plane, tilted plane,
hemisphere, ridge, pocket corner) for each cutter, against a dense-sampling reference that knows
no contact types:

* the drop-cutter is never below a sample;
* it lies at most 5·10⁻⁵ mm above the reference for flat and ball cutters, a limit set by the
  reference's own sampling, and 10⁻⁷ mm above it for a bull-nose, the solve's bound;
* against the oracle's own opening (`ExactPart::opening`, computed independently; the oracle
  may not call the drop-cutter) on the same five meshes and 10⁴ points, it differs by at most
  10⁻⁷ mm for all three cutters (`the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points`
  in `crates/engine`, the M3 exit criterion's test).

Release build, one core: 10⁴ points take 5–60 ms (flat and ball) and 15–140 ms (bull-nose) on
those meshes. On a 180 000-triangle height field a point takes 7 µs (flat), 13–18 µs (ball) and
25 µs (bull-nose).

**The cutter fed along a segment** (`DropCutter::above_along(a, b, limit)`, M3.8): whether the
cutter location stays at or below a height everywhere on a horizontal segment, certified rather
than sampled. Per triangle the cutter location is concave in the tip's position (its hypograph is
the Minkowski sum of the triangle and the reflected cutter, both convex), so along the segment it
is a concave function on the stretch where the disc reaches the triangle, an interval in closed
form; golden-section search with the chord bound of the edge solve settles it. Boxes and
triangles whose top less the profile at their distance from the segment lies at or below the
height are skipped. The answer is `None` or a point where the height may be exceeded, the first
found in the index's order.

### Strategy output (`pathcraft-strategy` → `pathcraft-linking`)

Every strategy returns the same type, and linking is its only consumer. It is the interface the
strategies share, so a change to it is a shared change (AGENTS.md, "Parallel agents"):

```text
Toolpath { axis: UnitVec3,            # one tool axis for every chain (workpiece frame)
           chains: [Chain],
           reorder: bool }            # linking may reorder the groups to shorten rapids
Chain    { points: [Vec3],            # tool-tip positions; entered at points[0], fed through all
           bends: [Straight | Arc { center: Vec3, ccw: bool }],
                                      # the shape of each move (points[k] → points[k+1]); empty:
                                      # all straight. An arc lies in the plane normal to `axis`
                                      # (ccw about it), below a full turn; a helix when its ends
                                      # differ along the axis
           material_top: f64,         # highest remaining material under the entry, along axis
           enters_material: bool,     # the entry lowers the tool into material
           dwell: Option<f64>,        # seconds at the last point (drill dwell)
           group: usize,              # consecutive chains of one group stay together, in order
           entry_room: f64,           # how far the centre may move from the entry at depth; 0 = unknown
           waste: Option<Side>,       # side of the travel where a lead may go; None = no such side
           lead_room: [f64; 2],       # largest lead-arc radius at the first and last move
           line_room: [f64; 2] }      # longest straight lead before the first, after the last move
```

The strategy measures, linking decides: a strategy reports the room it knows about (`entry_room`,
`lead_room`, `line_room`, `waste`), and linking chooses the entry, leads and order within it,
or returns an error naming the room it lacks. Strategies never add entries, leads or rapids.

**Fixed-axis by design.** One `axis` holds for every chain; points are tip positions,
`material_top` is a height along the axis, and `waste` is a side in the plane normal to it,
the plane the arcs lie in.
That covers 3-axis work and indexed 3+1 (M6: one `Toolpath` per index position, in a rotated
frame). Simultaneous work (M7) needs a `Pose` per point and clearance as a surface; it gets its
own chain type then. Until it exists, strategies match the full tool-axis policy and return
`unsupported_axis_mode` for the rest (golden rule 7, §12).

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
  shape: Line | Arc { center: Vec3, normal: UnitVec3, ccw: bool, turns: u32 },   # helix = arc with Δ along normal;
                                                     # start = end in the plane: a full turn (as in G-code)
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
  checks the joint-linear path that was actually emitted ([oracle.md](oracle.md) §2).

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
  and feeds in deg/min. A rotary axis may be `"removable": true` (a 4th-axis unit taken off
  the table for 3-axis work) and carry its `body` (a keep-out shape in machine coordinates, the
  unit's housing and tailstock) (D44). Linear axes carry `min` and `max` in mm. Axis letters are X, Y, Z for
  linear and A, B, C for rotary axes; every axis appears once in the chain, linear ones on the
  tool side. `controller.overrides` defines no keys yet, so any key is an error.
* v1 reads and validates every machine definition, rotary axes included, so a 4-axis machine
  can run 3-axis jobs. v1 posts never emit rotary words. A job that would need a rotary joint to
  move returns `unsupported_axis_mode`.
* `tool_change.procedure`: `split_files` (default) | `m6` | `m6_then_probe` | `pause_m0`.
  * **`split_files`** is the default on every controller: one file per tool, each with the full
    preamble, so no modal state leaks from one tool to the next. Stock GRBL 1.1 rejects M6, and
    it cannot jog while held by M0, so a mid-program pause is no clean place to touch off Z.
  * `m6` / `m6_then_probe` only when the machine definition says the controller handles M6
    (grblHAL with tool change, FluidNC with a changer, LinuxCNC, Mach, …). `pause_m0` is opt-in.
  * Each file's header comment names its tool and says to re-zero Z, and its first move after the
    preamble goes to the clearance surface. A wrong physical zero is the one risk the oracle cannot
    see.
  * The oracle verifies a split job as one sequence on one stock model ([oracle.md](oracle.md) §1).
  See the tool-change rule in [gcode.md](gcode.md) §1.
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
* **Conventions** (product of exponentials, each joint's screw given in the zero
  configuration). Joint values are what G-code commands: linear in mm relative to the WCS,
  rotary in radians in code (degrees in files). With every joint at 0 the tool tip is at the WCS
  origin with axis +Z, and the workpiece frame is the WCS. `Machine::chain(wcs_origin)` converts
  a machine definition: the WCS origin in machine coordinates (from `wcs_hint` or a measurement)
  moves rotary pivots and linear travel limits into WCS terms; without it linear limits are
  unknown, and a machine with rotary axes is an error. v1 chains have exactly three linear joints
  with independent directions. `ik` without rotary motion keeps every rotary at its previous
  value and returns `NeedsRotaryMotion` when the pose's tool axis would need another value.

---

## 6. Post-processor design (`pathcraft-post`, L4)

* **A single generic RS-274 writer** is configured by a `Dialect` table (data, versioned in the
  crate). Each controller is one `Dialect` value plus, when needed, a small Rust `hook` for
  behaviour that cannot be expressed as data (e.g. GRBL tool-change splitting). No user
  scripting in v1: it would be a determinism and safety hazard.

```text
Dialect {
  id: "grbl-1.1" | "smoothieware" | "linuxcnc" | ...,
  units: Mm | Inch,                         # program units; IR is always mm
  decimals: { mm: 3, inch: 4, deg: 3, feed_mm: 1, feed_inch: 2, rpm: 0 },
  arcs: { ijk: true, r: false, planes: [G17], max_radius, min_radius, linearize_tol: 0.002 },
  canned_cycles: { g81, g82, g83, g73 } -> bool,     # false ⇒ expand to G0/G1 (default: false everywhere; opt-in per machine)
  comments: Paren | Semicolon | None,  max_line_len: Option<usize>,
  line_numbers: Off | Every(n),  program_delims: Option<'%'>,
  preamble: [Word],   postamble: [Word],             # see below
  tool_change: M6 | M6Probe | PauseM0 | SplitFiles,
  supports: { g43: bool, g61: bool, g91_1: bool, unit_words: bool, m7: bool, m8: bool, g53: bool },
  rotary: { words: [A | B | C], wrap: Continuous | Shortest | Signed,      # how the controller treats
            feed_mode: InverseTime | DegPerMin | None, tcp: None | G43_4 }, # rotary moves; empty = no rotaries
  # never emitted by any dialect: G28, G28.1, G30, G92, G10, G41/G42, R-format arcs, N numbers
  # (semantics diverge across controllers; see gcode.md §2)
}
```

* **v1 controllers.**
  * Committed for v1.0: **GRBL 1.1**, **Smoothieware** (CNC build) and **LinuxCNC**.
  * Conditional: **grblHAL**, **Mach3/Mach4** and **FluidNC** are in v1.0 only if the owner signs them
    off by M5; otherwise they follow in v1.x.
  * v1.x, each a small data profile once tested on hardware: UCCNC, Centroid, MASSO, Carbide Motion.
  * Not targeted: Marlin (G0 is an alias of G1).
  * Reason: every v1 dialect needs the owner's sign-off on hardware or an official simulator (M5),
    so the list follows what can be signed off. Smoothieware's documented hazards (G28 homes, G30
    probes, G53 applies to the next line, G3 "not modal", `;`-only comments) are all avoided by the
    safe subset ([gcode.md](gcode.md) §1): PathCraft never emits G28/G30, retracts in the WCS on
    Smoothieware, repeats the motion word on every line, and uses `;` comments there.
  * Before the Smoothieware post is written (M1), these are verified on the owner's machine and
    recorded in gcode.md: whether I/J are incremental (G91.1 is not listed), how it treats the
    unlisted preamble words G94, G40, G49 and G80 (rejected or silently ignored), which firmware
    build and `grbl_mode` it runs, and how strictly it checks arc radii.
* **Mandatory preamble** (golden rule 1). The writer *always* emits, in this order, before any
  motion: units (`G21`/`G20`), plane `G17`, absolute `G90`, arc mode `G91.1` where the dialect
  supports it, feed-per-minute `G94`, cancel comp `G40`, cancel canned `G80`, cancel TLO `G49`
  where supported, exact path `G61` where the dialect documents it (D29, [gcode.md](gcode.md) §1),
  WCS select (`G54`…). A post cannot turn these off. The oracle independently
  checks that units, plane and distance mode are set explicitly before the first motion.
* **Postamble**: spindle off, coolant off, retract to `safe_z` with `G0` in the WCS on every
  controller (never `G28`, and no `G53` in v1), `M30` (or `M2`). Reason (D26): the oracle can
  verify a retract in the workpiece frame without the machine's `wcs_hint`, and a per-machine
  `G53` height could drive into a limit switch if wrong. A `G53 G0 Z<machine_safe>` after the
  WCS retract is a possible later opt-in per machine (a format change, owner decision).
* **Built: the GRBL 1.1 and LinuxCNC posts.** The writer validates the IR, turns every pose into joint
  values with `kin::ik` on the machine's chain (the envelope is checked when `wcs_hint` gives the
  WCS origin), and writes: three header comments (job, tool, "set Z zero for this tool"), the
  preamble as `G21` / `G17 G90 G91.1 G94` / `G40 G80 G49` / (`G61` on LinuxCNC) / `G54`, a first `G0 Z<start>`, the
  items (only changed axis words, the motion word on every line, `F` when it changes), and the
  postamble `M5` / `M9` / `G0 Z<safe_z>` / `M30`. Split-file tool changes give one file per
  tool. A feed is checked as written against `max_plunge` for a pure descent along the tool axis
  and `max_cut` otherwise; the spindle speed against its range and direction. IR arcs are
  written as G2/G3 (below). Drill cycles (`Item::Cycle`, opt-in, not produced by any strategy)
  and pauses return `unsupported`; nothing is dropped. The engine verifies LinuxCNC output with
  the reader's RS274NGC profile (G61 exact path; its 0.002 mm arc tolerance is stricter than
  LinuxCNC's own).
* **Feed decimals** (D25): `F` has 1 decimal in mm and 2 in inch, trailing zeros trimmed
  (`F1200`, `F333.3`). Integer feeds would round inch feeds by up to 4 % and computed feeds
  (feed modulation, inverse time) up, past limits the oracle checks exactly; so the post
  rounds to nearest and checks the rounded feed against the machine limit before writing it.
* **Number formatting**: a single function `fmt_fixed(x, decimals)` built on Rust's `core::fmt`,
  which formats exactly and the same on every platform. Negative zero becomes `0`.
  Trailing zeros are trimmed per dialect.
* **Exactness after rounding** (`post::arc`): an arc is written as pieces of at most 90°
  (never a full circle, never a P word), each starting where the controller is (the rounded
  previous end). For each piece the post tries the 5 × 5 grid centres around the rounded true
  centre and keeps the one whose written path (radius linear from start to end, as the oracle
  reads it) deviates least from the IR's circle, provided the written radii agree within
  0.001 mm (gcode.md §1) and the deviation is at most half a grid diagonal plus 0.0002 mm
  (0.0009 mm at 3 decimals, below `WALL_MARGIN`, so an arc moves the path no further than
  rounding moves a line). A piece no centre fits is halved, up to 4 times, then written as
  chords (below). Arcs with r < 0.05 mm or r > 5 m are chords (gcode.md §1). The arc's
  axis-aligned extreme points are checked against the travel.
* **Arc output.** G2/G3 only in the G17 plane, with incremental I/J (G91.1 where the dialect
  supports it). A dialect enables arcs only once its arc semantics are verified: on for GRBL 1.1 and
  LinuxCNC; off (linearised) for Smoothieware until the hardware check confirms incremental I/J
  (v1 controllers above), and for each conditional dialect until its sign-off confirms them. If a
  controller read I/J differently, every arc would cut in the wrong place, and the oracle, which
  applies the dialect's documented semantics, could not catch it. A per-machine "linearise all"
  override for controllers with poor arc handling is designed but not defined yet (the machine
  format's `overrides` is empty).
* **Linearisation** (arcs not in G17, dialects without verified arcs, radii outside the
  written range, pieces no centre fits, an arc before the controller's X/Y position is
  written): chords with both ends on the circle and a sagitta ≤ 0.00025 mm. They deviate from
  the arc to neither side by more than rounding plus 0.00025 mm (within `WALL_MARGIN` at
  3 decimals), so the post needs no idea which side the material is on. Profiles and pockets
  hand their arcs to the post as arcs (§3); where they keep straight edges themselves they bias
  them away from the material (`linearize_avoiding`).
* **Rotary output** (designed now, built in M6). Per block: inverse kinematics (§5.1), then
  unwrapping, then joint-space subdivision to `linearize_tol`, then feed conversion (inverse time
  where the dialect supports it, otherwise an error), then words. Rotary joints move only on the
  clearance surface unless the block is `Simultaneous`. v1 posts implement the `Fixed(+Z)` path
  and return `unsupported_axis_mode` for anything else.
* **Errors, never omissions**: unsupported tool axis, rotary axis, inch output on a dialect
  without G20, or a feed above machine limits all return `PostError` with the op id and IR
  index.

The safe common subset every dialect emits by default, and the cross-controller hazards behind
it, are in [gcode.md](gcode.md) §1–2.

---

## 7. G-code parser (`pathcraft-gcode`, L4, depends on geom only)

The parser reads arbitrary text. That covers PathCraft's own output, hand edits, and files from
other CAM programs (for `verify`). It is also the oracle's reader: a parser change can change what
the oracle sees, so the parser is part of the oracle's trust boundary and owned like it
([oracle.md](oracle.md), "Enforcement").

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
  and column. Turning joints into tool poses is the oracle's job ([oracle.md](oracle.md) §2), not the parser's.
* Rotary words and inverse-time feed (`G93`) are parsed in v1. How a controller wraps rotary
  angles is a dialect option. An arc block that also moves a rotary axis is an error.
* Canned cycles G81/G82/G83/G73 are to be expanded into canonical rapids and feeds, so the
  simulator sees exactly what the controller will do (R plane, G98/G99), once a dialect opts in
  to canned-cycle output; until then they are rejected (below).
* **Unsupported means an error, not a skip**: G41/G42 and G41.1/G42.1 (PathCraft never emits
  them; with them the controller offsets the path by a radius only it knows, so the oracle could
  not verify what is cut), G68 rotation, G51 scaling, macros, `O` subroutines, and parameters `#`
  are rejected with a location. The oracle cannot verify what it cannot interpret.
* The dialect is a parser option, because some semantics differ (e.g. GRBL's arc radius tolerance,
  or whether M6 is an error). The default is strict RS274NGC.

**Interface (M0).** `gcode::read(text: &[u8], &Profile, &Machine, &Limits) -> Result<Program,
Diagnostic>`; `Program { events, warnings }`; each `Event { kind, line, column }`. The first error
ends the read; warnings come with the program. `gcode::lex` gives the lexical layer alone
(blocks with words and comments). Every `Diagnostic` has a gcode.md §6 code, a 1-based line and
a byte column (line 0: a bad `Profile` or `Machine` argument).

* `Profile`: the dialect facts the reader needs (`rs274ngc()`, the default; `grbl_1_1()`), with
  `strict` (oracle) or `.lenient()` (preview). Strict reading rejects whitespace inside a word, a
  `%` line with text, a unit change after motion, and U/V/W words; lenient reading accepts them
  with a warning (or, for units, silently, because it is legal G-code). Unknown and unsupported
  codes are errors in both.
* `Machine`: facts the text cannot carry. `start: Joints` is where the program starts (in its
  WCS); its `a`/`b`/`c` fields say which rotary axes exist, and a word for a missing axis is
  `unsupported_axis_mode` at the word, in every profile. `wcs_origin: Option<Vec3>` is the WCS
  origin in machine coordinates; G53 moves are an error without it.
* `Limits`: line length (4096 bytes), lines and events (20 million each), listed warnings
  (1000, then one `W-LIMIT` with the count). Numbers above 1e9 in magnitude are `E-NUM`.
* Events: `Rapid`, `Linear`, `Arc`, `Dwell`, `Spindle`, `ToolChange`, `Coolant`, `Stop` (M0, M1,
  M60), `End` (M2, M30), `Message` (`(MSG, …)`), `StoreReference` (G28.1, G30.1), and `Mode`
  for every modal word stated in the program (units, plane, distance, arc distance, feed mode,
  WCS, path control, G40, G49, G80, G98/G99), so the oracle can check the preamble. `Linear` and
  `Arc` carry `f` and `feed_mode`: mm/min under G94, 1/min under G93 (F required in the block),
  mm/rev under G95. Changing the feed mode forgets F.
* Arcs: `center` lies in the arc plane through the start; the sweep is in (0°, 360°], a full
  turn when start and end are bit-equal in the plane, plus `turns` = P − 1. `ccw` is a positive
  turn about `normal` (G17 +Z, G18 +Y with plane axes Z, X, G19 +X). R-format arcs are read
  (NIST §3.5.3.1); a radius short of half the chord by at most the arc tolerance gives a half
  circle. An arc block with any rotary word is `E-ARC-ROTARY`.
* Words execute in NIST order (gcode.md §5); a word that has no effect in its block (e.g. `I`
  on a G1, `P` on a G17) is `E-WORD`, never ignored.
* G28/G30 motion is `W-G28` (owner decision; the oracle blocks on it, oracle.md §2): the move to
  an intermediate point is emitted as a rapid, then a `ReferenceMove` event; the position after
  it is controller state, so any later motion is `E-REFPOS`. M7 and M8 on one line is `W-M7M8`.
* Rejected because the reader would have to know controller state: a WCS change after
  motion (`E-WCS-MID`), G43 tool length
  offsets, G10 and G92 offsets, G38.x probing, and M48/M49. Canned cycles are `E-UNSUPPORTED`:
  PathCraft writes drilling as plain moves (§3, gcode.md §1).

The detailed parser specification (lexical layer, modal groups, per-line semantics, the
diagnostics catalogue and the round-trip requirement) is in [gcode.md](gcode.md) §3–7.

---

## 8. Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

The oracle judges programs; it never generates them. It replays the emitted G-code text against
part and stock and must pass every program before it is written out. Its design priorities, in
order: **independent, simple, correct, then fast.** Each finding is `block` (safety: the program
fails and no file is written), `warn` (quality: the file is written, the warning stays visible) or
`metric` (a number the corpus floors compare). The full design (inputs, pipeline, severities,
tolerances, analytic tests, reference corpus) is in [oracle.md](oracle.md), which belongs to the owner.

It is implemented for flat, ball and bull-nose cutters (M0, M1.15, M3.3) and 3-axis motion:
`verify` and `verify_sequence` (a split job on one stock model), strict reading, static checks,
the closed-mesh check, the heightmap with the sweep (closed form for flat cutters,
golden-section search for ball and bull-nose) and its order-dependent checks
(rapid contact and clearance, shank, ramp angle, cutting with the spindle off), arcs and helices
as chords within `cell/20` that the safety checks treat conservatively, exact contact checks
against `KeepOut` fixtures, the exact part check, the comparison with part + allowance and the
achievable surface of the program's tools, the measured scallop for ball and bull-nose
programs, and the JSON report. Cutters it does not simulate (the M5 kinds) are `block` findings
(`invalid_input`) until their sweep lands, and so is rotary motion (M6,
`unsupported_axis_mode`).

---

## 9. Command registry (`pathcraft-engine`, L5)

```rust
pub trait Command {
    const ID: &'static str;                 // "job.run", "gcode.verify", ...
    type Params: DeserializeOwned + JsonSchema;
    type Output: Serialize + JsonSchema;
    fn docs() -> CommandDocs;               // summary, markdown body, side effects, examples
    fn run(ctx: &mut Ctx, p: Self::Params) -> Result<Output<Self::Output>, CommandError>;
}
pub struct Output<T> { pub value: T, pub diagnostics: Vec<Diagnostic> }   // warnings never vanish
pub struct Diagnostic { severity, code: &'static str, message, location: Option<Location> }
pub enum Location { Param(JsonPointer), File { path, pointer | line, column }, Op(OpId), Point(Vec3),
                    GcodeLine(u32), Job(JsonPointer) }   // Job: into the session's open job; Region(Polygon) joins with the first strategy that reports regions
```

* The `Registry` erases types to `invoke(id, serde_json::Value) -> Result<Value, CommandError>`.
  **UI, CLI and MCP all go through `invoke`.** The UI's typed helper `ctx.call::<C>(params)`
  serialises and dispatches by id, so no hidden fast path exists. A test asserts that every
  CLI subcommand and MCP tool maps to a registry id, and that every id is reachable from both
  (`call` in the CLI, one tool per id in MCP).
* **Examples are tests.** `docs().examples` (params + expected output or expected error code)
  run in `cargo test -p pathcraft-engine`. The schema is produced by `schemars` and snapshot-tested
  (`schemas/commands.json`: every id with its docs, params and output schemas).
* `invoke` returns `{ "value": …, "diagnostics": [ … ] }`; a failure is a `CommandError { code,
  message, location, diagnostics }` that carries every problem found (all validation errors of a
  job, for example). Job and part problems point into the file (`File` with a JSON pointer, or
  line and column for syntax errors) or, for an inline job, into the params (`/job/…`).
* `Ctx` holds a `Session` (the job open for editing with its history, imported parts, the last
  generated programs) and a `Host` trait for I/O (`read(path) -> bytes`, `write(path, bytes)`),
  provided by the front end. This keeps the engine free of `std::fs` (§11). MCP gets undo for
  free.
* Initial ids (M0 in bold): **`command.list`**, **`command.describe`**, **`job.validate`**,
  **`job.run`** (generate + post + verify), **`gcode.verify`**, **`sim.render_png`**, **`part.import`**,
  **`toolpath.generate`**, `job.new`, `job.open`, `job.save`, `op.add`, `op.update`, `op.remove`,
  `post.export`, `machine.list`, `post.list`. Built so far:
  `command.list`, `command.describe`, `job.validate`, `part.import` (STL, 3MF, STEP on native
  builds, DXF, SVG; the format from the extension), `toolpath.generate` (parts
  imported with their sha256 checked, strategy, linking, `ir::validate`), `job.run`,
  `gcode.verify`, `sim.render_png`, `machine.list` (the machine library the front end loaded:
  id, name, dialect and axes of each machine, a linear axis with its direction and travel, for
  the UI's machine choice and its travel notice, §9.1), `tools.load` and
  `tools.check` (the user's tool library, `pathcraft.tools/1`, from its text or a path, or the
  demo tools of a fresh installation; an edited library checked before a front end stores
  it; M2b.25, §9.1), `view.scene` and `sim.stock` (below), and the editing commands below.
* **Editing** (M2.2; `engine::edit`, `commands/edit.rs`). The session holds at most one job
  open for editing, with its undo and redo stacks. `job.new` (an empty job for a machine),
  `job.open` (a file, or an inline job) and `job.get` (the job with every default written out,
  `modified`, the undo and redo lists) manage it; `job.save` writes it (canonical JSON, the same
  bytes for the same job). Opening or creating a job over unsaved edits is the error
  `unsaved_changes` unless `discard: true`. Edits:
  * `job.edit`: a JSON Patch (RFC 6902: `add`, `remove`, `replace`, `move`, `copy`, `test`)
    with pointers into the job, so every field (setup, stock, WCS, clearance, part placement,
    tools) is editable with one general command;
  * `op.add` (a setup's operation as in the file; without an id it gets the first free
    `op-<n>`), `op.update` (a JSON Merge Patch, RFC 7396, of one operation by id; `null` resets a
    field to its default), `op.remove` and `op.move` (run order, or another setup), because
    operations are what the UI edits most and their ids are stable where array indices are not;
  * `job.undo` and `job.redo`.

  Each edit is one undo step. The candidate job goes through the job model's own parser and
  validator (`Job::from_json`), so only a valid job is ever accepted: a rejected edit returns
  every problem (`Location::Job`, a pointer into the job as the edit would have left it, or the
  params for a patch that does not apply) and leaves the job and both stacks unchanged. An
  accepted step stores two patches diffed from the canonical JSON before and after (objects
  member by member, equal-length arrays element by element, anything else replaced), not
  snapshots, so the history costs what the edits change; undo applies the backward patch and
  returns the job byte for byte (`Job::to_json`), redo the forward one. A new edit clears the
  redo stack; an edit that changes nothing records no step (`no_change`); the history keeps
  1000 steps (`undo_trimmed` when the oldest goes). Results list the changed pointers
  (`changed`), from which the UI marks operations out of date (§9.1). `modified` compares
  numbered states with the saved one, so undoing back to the saved state clears it.
  `toolpath.generate`, `job.run`, `gcode.verify`, `sim.render_png` and `job.validate` take
  `session: true` to work on the open job with its unsaved edits (part paths relative to its
  file). The edit commands change only the session, so MCP marks them `readOnlyHint`; examples
  that need an open job prepare it with `before` calls.
* **The pipeline** (`job.run`): generate, post for the machine's controller dialect, then the
  oracle on the posted text, every file of a split job as one sequence on one stock. The engine
  builds the oracle's plain inputs: the part moved into the WCS, the stock box, the reader
  profile of the dialect, the tools by T number, the machine chain and limits, `safe_z` as the
  clearance plane, the setup's largest allowances, and the owner's tolerances. Any `block`
  finding fails the command with `verification_failed` and every finding as a diagnostic, and no
  file is written; files are written only after every file of the setup has passed. Without
  `output` the text comes back in the result. The result's `ops` says which lines each
  operation wrote (the post's line map: runs of `file`, `first` and `last` line, in program
  order; a tool change, which with one file per tool writes the file's header and preamble too,
  belongs to no operation), so a front end names the operation of a finding by its file and
  line (the Verify tab, §9.1). The oracle judges one part per setup: operations
  on several parts, or on 3D parts and drawings together, need the setup's `verify_part`.
* `gcode.verify` builds the same inputs for files given by path; a failed verification is a
  result (`pass: false`), not a command error.
* `sim.render_png` runs the same pipeline (or, with `gcode`, reads files as `gcode.verify`
  does) and draws the oracle's final heightmap (`verify_sequence_with_stock`, read only; the
  engine simulates nothing itself) as a hillshade seen from above: +Y up, Horn's 3 × 3 slope,
  Lambertian light from the north-west at 45°, uncut stock sand-coloured, cut stock blue from
  the stock bottom to its top, no stock dark grey. The longer side has `size` pixels (default
  1024, at most 4096) and never more pixels than heightmap cells. It draws failing programs too,
  so a gouge can be seen, and reports `pass` and the oracle's report, and for the setup's own
  program `job.run`'s `ops`, failing programs included. It writes no G-code. The
  PNG (RGB 8-bit, fixed filter and compression, no ancillary chunks) depends only on the
  inputs; without `output` it comes back as `png_base64`.
* `view.scene` (M2.4) is what the 3D view draws, so the UI gets it the way the CLI and MCP
  would: the job's parts (a solid as an indexed mesh, a drawing as chords) and the setup's
  stock box, in the workpiece frame, and the program the last `toolpath.generate` or `job.run`
  left in the session for the same job source and setup, as one chain of segments
  (`engine::preview`). It regenerates nothing; until a program exists the result says
  `no_toolpath`. Each point carries the tip and the tool axis (rule 7); each segment a class
  byte: the IR's move kind and feed class (rapid, cut, plunge, ramp, lead-in, lead-out, link),
  a drill cycle's feed (`drill`), an indexed reorientation (`reorient`), plus a flag for chords
  of arcs. Arcs and helices become chords within `tolerance` (default 0.01 mm) with the
  deterministic math of `geom::m`; a drill cycle becomes its G81 path (to the hole at the
  start height, the retract plane, the bottom, back up; pecks and dwells change only the
  timing). Bulk arrays are base64 of little-endian `f32`/`u32`/`u8`, so a million segments are
  about 33 MB of JSON rather than hundreds; more than `max_segments` (default 4 M, at most
  16 M) is an error, never a shortened preview. A setup's stock and coordinate origin need no
  operation (`strategy::setup_frame`, the resolution `Context::from_job` uses for each
  operation), so a setup without operations comes in its workpiece frame with its stock, only
  without a toolpath (M2b.10). A job without a setup has its parts in the job frame without
  stock (`frame: "job"`, `setup` empty, the info `job_frame`); with several setups one must be
  named. The workpiece frame's origin is the point (0, 0, 0), `wcs_origin` its place
  in the job frame. The
  preview is only for looking: the oracle judges the posted program, never this. For picking
  in the 3D view (M2b.6) a drawing lists the chords of each curve (`curve_lines`, in the order
  of `geometry.select.curves`), and a program that `job.run` posted carries each segment's
  G-code line (`toolpath.gcode`: `lines_u32`, the 1-based line per segment, 0 for none, and
  `files`, the `job.run` file of each run of segments). The lines come from the post itself:
  `post::post_mapped` returns, beside the files (the bytes `post` writes), the lines each IR
  item wrote, which `job.run` keeps in the session with its program (`toolpath.generate` posts
  nothing and drops them); an arc the post splits into several G2/G3 lines names its first.
* `sim.stock` (M2.6) is simulation playback from the oracle's stock model, never from the
  preview (§9.1). `job.run` keeps in the session, for its job source and setup, the files the
  oracle judged with its inputs, its verdict and its final heightmap, whether it passed or not
  (a failing program can be watched; nothing is written or returned from there). Without them
  `sim.stock` runs the pipeline of `job.run` once itself (writing nothing) and keeps the
  result, so it works from the CLI too. A **step** is a line with at least one move, over the
  files in order; `at: k` (default: the last step) asks for the stock after the first `k`
  steps. Below the last step, that is the oracle's own final stock of the program cut off
  after the line of step `k` (`verify_sequence_with_stock` on the prefix, the earlier files
  whole; `k = 0` cuts before the first line): the oracle reads line by line and sweeps the
  moves in order on one stock model, so what it holds after a line does not depend on later
  lines (oracle.md §2 step 3, "Order"), and the grid depends only on the stock, the
  resolution and the tools. The oracle's `stock_snapshots` returns that stock bit for bit for
  many cut points in one pass without its checks (oracle.md §2 step 3, "Snapshots"); the
  engine passes it each step's file and line, which the oracle cuts with the reader's line rule
  (`first_lines`, the rule the steps are numbered by), and simulates nothing itself. `at_many` asks for more stocks in the same
  pass, returned in `stocks` in the order asked; the pass runs up to the furthest step asked,
  so a batch costs about one snapshot at that step. One call returns at most `max_stocks`
  stocks (in every result): the oracle's snapshots × cells within its 64 M cells, the returned
  cells within 64 M, and at most 256; more is an error, never a shorter list. Measured (the
  view's 256 K cells, release build), one step at the halfway point and 16 steps around it in
  one call, before (a prefix verification per step) and after: 01-block 0.62 → 0.05 s and
  9.2 → 0.35 s, 07-pocket-rect 0.73 → 0.12 s and 11.4 → 0.37 s, 16-linuxcnc-plate 1.37 →
  0.17 s and 22.9 → 0.44 s, 08-pocket-island 3.49 → 1.56 s and 56.0 → 1.89 s. In a debug
  build (the oracle optimised, the engine not) reducing and encoding a grid adds about 60 ms
  per stock: 16 steps take 1.2–1.5 s, 2.8 s for 08. The stock comes as a grid of `f32`
  heights (base64, little-endian), each clamped to the stock box's bottom and top, the bottom where no material is left; `stride` reports each block of
  `stride × stride` cells as its lowest height, by default the smallest stride that fits
  `max_cells` (default 1 M cells, at most the oracle's 64 M), and a grid larger than
  `max_cells` at the given stride is an error naming the stride that fits, never a cut-off
  grid. With `include_path` (default) the result also has the path as the oracle reads it:
  the files read with the dialect's profile in strict mode, joints turned into poses by the
  oracle's forward kinematics (`oracle::fk`, which splits moves that turn a rotary joint),
  arcs as chords of equal angle (`oracle::arc`) within `tolerance`, points with the tip and
  the tool axis (rule 7), a class per segment (rapid, feed, arc chord, or the jump to the next
  file's start, which is not a move), each step's segment end, file and line (so a G-code view
  can follow playback), and the tool loaded from each step on. More than `max_segments` is
  an error. A file the reader rejects has no steps and is a warning at its line. Same inputs,
  same bytes; no G-code is returned.
* **Explanations** (`engine::explain`, M2b.3): one table gives every code a command can report
  a title, what it means and what to do, in plain language for people who run CNC machines:
  the engine's codes, the job model's, the strategies', the post-processor's and the IR's, the
  oracle's findings, the G-code reader's codes (in a finding's `detail`) and the front ends'
  guard (`internal_panic`, `session_reset`); 108 codes. It is in the engine, the lowest crate
  every front end uses, so the CLI and MCP can show the same text as the desktop UI's Messages
  tab. A code keeps one meaning wherever it is raised (`envelope` from the post or the oracle),
  so one entry fits each; the exception is `parse` at a command's params (an edit or an inline
  job the job format cannot read), which `explain_at` explains as a malformed request, from the
  desktop app a PathCraft bug. The test `every_code_has_an_explanation` reads the codes from their
  definitions in the source (every code-shaped `const … &str`, and the literal codes of
  `CommandError::new`, `Diagnostic::new` and the like, test code left out) and fails for a code
  without an entry and for an entry whose code is gone. **Plain words** (M2b.11): `cause` picks
  what a front end for people shows under the title: the message itself when `is_plain` finds
  no command id, JSON pointer or term of the format's reader in it (a backtick, `(s)`,
  "params", "variant", "expected one of", …), shown by `display_text` (decimals rounded to
  0.01, below that to two significant digits, so `416.00000000000006` is `416`; absolute paths
  of files cut to their names; first word capitalised), and otherwise the entry's meaning. The
  25 codes met most often (the corpus runs, the UI review's walkthroughs, then the codes the
  tests raise most) have copy written for that reader; a test keeps it plain.
* Part hashes use an in-crate SHA-256 (FIPS 180-4), so hashing adds no dependency.
* **CLI** (`pathcraft-cli`): each subcommand is one registry id: `list`, `describe <id>`,
  `validate <job>`, `import <part> [--inch]` (STL, STEP, 3MF, DXF or SVG), `generate <job> [--setup <id>]`, and
  `run <job> [--setup <id>] [-o <out.nc>]`, `verify <file.nc>... --job <job> [--setup <id>]
  [--tool <n>]...`, `render <job> -o <out.png> [--setup <id>] [--gcode <file.nc>]...
  [--tool <n>]... [--size <px>]`, `call <id> [<json> | @<file>]` for any id, and
  `mcp [--root <dir>]...` for the MCP server. Output is JSON on stdout (`{"ok": true,
  "value", "diagnostics"}` or `{"ok": false, "error"}`); exit codes 0 success, 1 the command
  failed or a verification did not pass, 2 bad usage. The machine
  library is `--machines <dir>`, else `$PATHCRAFT_MACHINES`, else `./machines`; a machine file
  that does not load is a warning on stderr. The host writes files atomically (temporary file,
  then rename), and the panic guard turns an escaped panic into `internal_panic`.
* Versioning: ids are stable. Breaking param changes bump `Command::VERSION` and keep the old one
  available for a release.
* MCP (`pathcraft-mcp`, run as `pathcraft-cli [--machines <dir>] mcp [--root <dir>]...`): each
  command becomes one MCP tool (`.` → `_`, so `job.validate` is `job_validate`), with the params
  schema as `inputSchema` and the docs (summary, then body) as `description`. PNG outputs are
  returned as MCP image content: a result's `png_base64` field leaves the text block and
  becomes an `image` block (`image/png`). Every registry command is exposed;
  `Server::new` refuses to start if two ids map to the same tool name.
  * **Transport: stdio only**, started by the agent host as a local subprocess: one JSON-RPC
    2.0 message per line on stdin and stdout, nothing else on stdout (warnings go to stderr).
    There is no network listener, so there is nothing to authenticate. A remote transport
    (streamable HTTP) needs its own authentication design and is a separate decision.
  * **Protocol:** `initialize` (revisions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05;
    a client asking for another one is offered 2025-11-25; capability `tools` only), `ping`,
    `tools/list` (all tools at once, no cursor) and `tools/call`. Notifications are accepted and
    never answered; calls run one at a time, so there is nothing to cancel. Requests before
    `initialize` are served, not refused. Malformed input gets a JSON-RPC error and the server
    keeps reading: not JSON (-32700), batches, non-objects, a bad `id` or `jsonrpc` (-32600), an
    unknown method (-32601), bad params or an unknown tool (-32602). A line longer than 16 MiB
    is discarded with an error, so input never sizes an allocation beyond that; EOF ends the
    server with exit code 0.
  * **Results:** `tools/call` goes through `Registry::invoke` inside the same last-resort guard
    as the CLI (`pathcraft_mcp::invoke_guarded`). Success is a text content block with the
    `{"value", "diagnostics"}` JSON and `isError: false`; a command error is a text block with
    the `CommandError` JSON (`code`, `message`, `location`, `diagnostics`) and `isError: true`,
    so an agent sees the same codes and locations as a CLI user. After an `internal_panic` the
    session is cleared (an `info` diagnostic `session_reset` says so), because a half-run command
    may have left it inconsistent; parts and programs load again from their files. The open job
    and its history stay: an edit replaces them only after it has fully succeeded, so a panic
    cannot leave them half-changed, and the unsaved edits are the user's work.
  * **File access** is confined to the workspace roots given with `--root` (`RootedHost`).
    Roots are canonicalised at start; a missing root is a usage error. Paths are resolved
    (symlinks, `..`) before the root check: a read canonicalises the file, a write canonicalises
    the parent directory and writes the file name inside it (atomically, as the CLI does; a
    write over a symlink replaces the link, never its target). A relative path is taken
    relative to the first root, never to the current directory. Without a root, every file read
    and write is refused. The `initialize` instructions name the roots. The machine library is
    loaded at start from `--machines` (as for the CLI), not through the roots.
  * Commands that write files (`job.save`, `job.run` with an output path, `post.export`, …) carry
    MCP's `destructiveHint`, read-only ones `readOnlyHint`, so hosts can ask the user before a
    write. Every tool carries `openWorldHint: false`.
  * **No machine control.** The registry has no command that talks to a machine (§1), so the MCP
    server cannot move one.
  Implementation: a hand-rolled, synchronous stdio JSON-RPC loop in `pathcraft-mcp`, with no
  dependency beyond the engine and `serde_json`. The official SDK `rmcp` was the first choice,
  but its stdio transport (`transport-io`, 3.7.0) enables tokio's `net` feature, which
  `deny.toml` bans (§13), and even without it the SDK pulls tokio, futures, tracing, uuid and
  chrono under an Apache-2.0-only licence for four methods. The loop is small enough to keep
  current with the spec; adopting rmcp later only replaces `serve` behind the same `Server`.
  Structured tool output (`outputSchema`, `structuredContent`) is not sent yet.

### 9.1 Desktop UI (`pathcraft-ui-egui`, L6)

The workflow is the familiar one (setups, operations, a tool library, simulate and verify), so
users of other CAM programs find their way. The visual design, layout and naming are
PathCraft's own; no other program's assets or layouts are copied (AGENTS.md rule 8). The UI is a
thin shell: every action is a registry command, shown as that command (copyable for the CLI or
MCP). The audience is people who run CNC machines: easy to understand, but not a beginner's
wizard.

**Layout** (D42; details are settled while it is built):

* **Ribbon** at the top, in tabs: Job (file, setups, tool and machine libraries), Geometry
  (import, move, rotate, scale, mirror), Toolpaths (operations by kind, their order),
  Simulation (playback, the verify report), Export (G-code, verify a foreign file). A strip
  beside the tabs stays visible on every tab: **Calculate all** and the job status (operations
  out of date, the last result). The active setup, which every panel shows, is chosen in the
  job tree.
* **Left panel**: the **job tree** (D56), in the order work is done in the shop: Machine, Tools,
  Parts, the setups (each with its stock, coordinate origin, workholding and clearance, its
  operations in run order and its program), each node with its status (verified, out of date,
  failed) and a placeholder row for what is still missing, the next one marked. Selecting a
  node shows it in the inspector, and selecting a setup's node makes it the active setup; a
  placeholder only navigates. The tree takes the place of the panel's two former tabs (Setup;
  Geometry & operations), the tool library window and the strip's setup selector (M2b.17,
  below; its placeholders, the next mark and failures on their operation are M2b.18's).
* **3D view** in the middle: part, stock, toolpath coloured by move class, rapids, simulated
  stock as layers; standard views; the playback bar.
* **Inspector** on the right: the properties of the selection.
* **Bottom panel**, always present, four tabs (it can be collapsed to its tab row and opened
  again, to give the 3D view room; D55): **Verify** (findings by severity, click to
  locate), **G-code** (the posted text, in step with playback), **Commands** (every action as
  its command with its parameters, copyable; it stays visible, with the command lines in the
  tooltips, D60), **Messages** (the errors and warnings of the
  actions, each with an explanation of its code, its location and what to do; a count badge,
  a short toast for a new error).
  The verdict never reads as a clean pass while warnings stand: a program that passed with
  warnings (a leftover beyond the limit among them, `unexpected_leftover`) says "Passed with N
  warnings" in the warning colour (D57). Export needs no acknowledgement for a warning: a
  leftover is uncut material, which the next pass or the operator can see, not a gouge or a
  collision, and blocking findings still lock export.
* **Status bar**: one line: why export is locked when it is (first), machine, dialect, axes
  in use, units, and the stock's and the part's bounding boxes.
* **Notices**: a part placed outside its setup's stock and a stock larger than the machine's
  travel are shown as notices (in the 3D view and the Messages tab), not as validator errors
  (D59): the job stays valid, and the oracle still judges what the program does (M2b.16,
  below).
* **Look**: dark theme only. Lengths in mm by default; inch is a display setting.

**Calculation is manual** (D42): an edit marks the operations it affects out of date; *Calculate*
(one operation, or all) generates, posts and verifies, never one without the others, so the view
and the report always agree. Export of a setup whose program is out of date asks first
("Program out of date – recalculate?"): *Recalculate* calculates the setup and then exports
what the oracle passed, *Cancel* exports nothing; the user decides, and nothing is exported
from a stale calculation (D61). Whether automatic recalculation is fast enough for large jobs, and
how much simulation and verification productive use needs, are open (roadmap, "Open").

**Built: the shell (M2.1).** `apps/pathcraft` opens an eframe window on wgpu and hands each
frame to `pathcraft_ui_egui::Shell`, which draws the layout above
in PathCraft's dark theme (M2b.1, below). The shell reaches the engine only
through a `Dispatch` (`invoke(id, params)`) that the front end supplies, and logs every command
it runs for the Commands tab as `pathcraft-cli call <id> '<params>'`; on its first frame it runs
`command.list`, `machine.list` and `tools.load` (the tool library, M2b.25) through the same
path. The app's `Dispatch` is the registry inside
`pathcraft_mcp::invoke_guarded` (§13), followed by `reset_after_panic`, which clears the session
after an `internal_panic` as the MCP server does
(the open job and its history stay). Its `Host` (`DesktopHost`) reads and writes
by absolute path only, atomically; a relative path is refused, because a desktop app's working
directory is wherever its launcher started it. The machine library loads as for the CLI
(`--machines`, `$PATHCRAFT_MACHINES`, `./machines`; `pathcraft_mcp::host::load_machines`), and
its problems, like every start-up problem, stay in the Messages tab as warnings. The UI's text
uses egui's bundled fonts (Ubuntu Light, Hack, two emoji fonts; OFL-1.1 and the Ubuntu Font
Licence are allowed for that crate only, D45), so it always has a font. Fonts in
`PATHCRAFT_FONTS_DIR` (every `.ttf`/`.otf`/`.ttc`, names with "mono" for monospace, at most 32)
come before them, and `pathcraft_ui_egui::fonts` parses each with skrifa before egui sees it,
because egui panics on a font it cannot parse; a file that does not parse is left out and
reported. The window icon is drawn in code. A panic in
the window system itself (a missing system library such as libxkbcommon-x11) ends the app with
an error message, not a crash. Screen-reader support (eframe's `accesskit` feature) is off for
now (roadmap, "Open").

**Built: the layout and editors (M2.3).** The shell keeps no job model: after every command
that may change the job it reads it again with `job.get`, and shows only that. Actions and the
commands they run (the tooltip of each button names its commands, from the table of actions, M2.8):

* *Ribbon.* **Job**: New job (machine from `machine.list`, name; `job.new`), Open, Save and
  Save as (`job.open`, `job.save`; through the file dialogs or by a typed path, M2b.5 below),
  Open recent (a job with unsaved edits is replaced only after the prompt of M2b.14 below,
  whose *Don't save* sends `discard`), Undo and Redo (`job.undo`, `job.redo`), Add and Remove setup
  (`job.edit`), and the tool library. **Geometry**: Import part (from the dialog or a typed
  path; `part.import` reads the file
  and reports its sha256, then one `job.edit` adds the part, its id from the file name);
  moving, rotating, scaling and mirroring a part is its transform in the inspector.
  **Toolpaths**: Add facing, profile, pocket or drill, Add Z-level roughing, raster finishing
  (`dropcutter`) or waterline, Move up and Move down (`op.move`), Remove
  operation (`op.remove`), Calculate setup. **Export**: Export G-code (M2.5, below).
  **Simulation**: Simulate, the 3D view's button under the same name (`sim.stock`, playback,
  M2.6), and "Open the Verify tab", the program node's button under the same name. Their grouping is M2b.2's (below). The strip: **Calculate all**,
  and the job status (operations out of date of all enabled ones, the last result, unsaved).
* *Left panel*: the job tree (M2b.17, below); the active setup is chosen there, and new
  operations go into it.
* *Inspector*: the editor of the node selected in the job tree: the job's machine (a choice
  from the library, one `job.edit` of `/machine`) with its axes and controller dialect; a setup
  (name, workholding, stock (box, from a part, cylinder) and material, work offset (WCS
  register) and coordinate origin, clearance, the part to verify against; fixtures are kept and
  counted, not edited yet); an operation (facing, profile, pocket, drill,
  zlevel, dropcutter, waterline: tool, geometry part and selection, the kind's own fields, with
  the stepover's unit in its label and the slope limit of a raster or waterline as an optional
  group, feeds, and the heights, entry, leads and retract its strategy reads (M2b.4, below);
  `op.update` with a JSON Merge Patch of what changed), a new operation (`op.add`; its feeds
  start from the tool's preset for the stock's material, else empty, never made up), or a part
  (units, its move and the rest of its 3 × 4 transform; `job.edit`); a tool of the job, with
  its feed presets (`job.edit`; a new tool is a flat end mill until the user picks ball or
  bull-nose, whose corner radius is then a field of its own, and is not centre cutting until
  the user says so); and a tool of the user's library (M2b.25, below).

An editor is a form over a value of the job: it knows which field is a number, a choice or an
enum, not what the values mean. Applying sends one command (one undo step) with only what
changed; an empty optional field is the format's default. A field that does not read as its
type (`abc`, `inf`, `NaN`, `1e400` for a length, `-2` for a count) is an error beside it, and
nothing is sent. What the values mean is the job validator's to judge, before anything is sent
(M2b.4, below): what it rejects (every problem with its pointer into the job,
`unsupported_axis_mode` for rotary workholding) is marked beside its field and listed in the
Messages tab with its location (M2b.3, below), one list of problems shown in two places. What
only a calculation finds (a helix wider than the tool, an unreachable region) comes from
Calculate. The typed values stay to be corrected. Lengths are mm; inch display is open
(roadmap, "Open").

*Calculate* runs `job.run` on the session's job (`session: true`) for a setup: generate, post
and verify in one command, never one without the others. A setup is the unit, because the oracle
verifies a setup's program as one sequence on one stock, so Calculate on an operation calculates
its setup. The shell keeps the job as each setup was calculated and the outcome (the program and
the findings for the bottom panel, M2.5). An operation is **out of date** when anything its result depends on
differs from that calculated job: the machine, the parts, its setup without the operations, its
tool, itself, or an operation before it in run order (they leave the stock it starts from).
Comparing jobs rather than collecting each edit's `changed` pointers makes an undo back to the
calculated state verified again.

**Built: headless tests (M2.1).** `pathcraft_ui_egui::harness` (feature `harness`; the crate's own tests and
the app's dev-dependency enable it) runs the shell in `egui_kittest` without a renderer: no
window, display or GPU, so it runs in `cargo test` on every CI platform. Tests find widgets by
their accessibility label, click them, run frames and read their rectangles. Text is laid out with
egui's bundled fonts; labels, layout and state are all there. Pixel snapshots need
egui_kittest's `wgpu` feature and a GPU or software adapter, and are not part of `cargo test`;
the example `cargo run -p pathcraft --example snapshot --features snapshot -- shell.png` renders the shell offscreen
that way (it ends with an error when there is no adapter). Given a screen name, or `--all <dir>`
for every one, it scripts the shell there first: the empty start, the pocket job of corpus 07
built through the UI with its operation editor, the setup's node, a tool of the job and one of
the library, the job tree's machine and program nodes (M2b.17), the job
calculated, a calculation that fails verification, a form with values that cannot be read, the
ribbon's Job, Geometry, Simulation and Export tabs over the calculated job, the editors of a new
facing, profile and drill and of the part, the pocket's Advanced section, values the job
validator marks, the 3D view's selection (a picked contour, a picked toolpath segment with
its G-code line), a large STEP part with a setup and no operations (review C28), the Export
tab after an export, the placement screens (M2b.16), and an editor with unsaved changes and a value marked on leaving its field (M2b.20). `--size WxH` draws them in a window of that size (1280x800 by default).

**Built: the visual style (M2b.1).** `pathcraft_ui_egui::theme` holds the look in one place,
PathCraft's own design: the palette (a dark slate background, the panels a step lighter, the
ribbon a step above them; one teal accent; colours for error, warning, info and ok, each
readable on every surface, which a test measures as WCAG contrast), the spacing, and a text
hierarchy (a panel's heading, a group's title, ordinary text, a field's label, a small dimmed
hint). Buttons are filled, lighter than the surface and raised (a shadow under them, a light top
edge; pressed, they sink); the one main action of a group (Calculate all, Calculate setup,
Export G-code, an editor's Apply or Add, Play) is in the accent colour. Input fields are darker
than the surface they sit on, with an inner shadow along their top: sunk, never mistaken for a
button. Choices in an editor look like fields, not buttons. `theme::apply` sets it on the
context (`apply_style`); egui's light theme is never used.

The widgets every panel builds with, and the later M2b packages build on: `group` (a framed group
with its title and an optional icon), `advanced` (a collapsed "Advanced" section, opened while
a field in it has an error), `ribbon_group` and `ribbon_stack` (a ribbon group and a column of
small buttons in it, M2b.2), `hint_line` and `status_line` (a hint or a status on one line),
`tab` and `tabs` (a tab strip, the selected tab underlined in the accent, an optional count
`Badge` beside the label), `ActionButton` (an icon before the text, or a large one above it for
the ribbon, or an icon alone with its label as tooltip and accessibility label), `field_row`
(the label in a column on the left, wrapped there when it is longer, or on a line of its own
above the field in a panel narrower than 260 points; the field, the unit after it in a column
as wide as the widest unit; the hint or the error under it, or from the label column in a panel
too narrow for a line of hint; a dot for a required field; nothing cut short, M2b.20),
`text_field`,
`notice` (a message framed and tinted in its severity's colour with its icon) and `status`
(coloured text after its severity's icon). Widgets keep their accessibility labels: a button's
is its text, a field's its whole label with the unit ("Cut feed (mm/min)", shown as "Cut feed"
and "mm/min"; `split_unit`), so tests and agents find them by the same names.

The icons (`pathcraft_ui_egui::icons`) are drawn in code with egui shapes on a 16 × 16 grid, one
colour, so they follow the text of the widget that holds them and dim with it: the job and file
actions, machine, setup, tool, part and import, the four 2D operation kinds and the three 3D
ones (Z-level roughing as terraces, raster finishing and waterline as parallel passes and level
contours over a curved surface), ordering and removing, Calculate and Export, the verification
report, the 3D view's fit and standard views, playback, and the severities and statuses. They are PathCraft's own designs, simple drawings of what an action works on, not
copies or redrawings of another program's icons (AGENTS.md rule 8; `ATTRIBUTION.md`, Assets).

Editors group their fields with the form's `Section` (a title, or "Advanced"; it adds no level
to the value, so grouping never changes what a form reads or writes; the groups are M2b.4's,
below). The job tree's rows carry their nodes' icons and statuses (M2b.17); the inspector puts
a title with the selection's icon above the editor. The ribbon's buttons and the strip carry
icons.

**Built: the ribbon (M2b.2).** Each ribbon tab is a row of labelled groups
(`theme::ribbon_group`), the general pattern of a grouped ribbon in PathCraft's own look: a
group's main action is a large button (its icon above the text, the group's full height), the
rest are small buttons stacked beside it (`ribbon_stack`), with the fields they use; the group's
name is under it, a thin line after it. The groups, left to right:

* **Job**: New (New job, the machine and name for it), File (Open… with the file dialog as its
  large button, Save, Save as…, Open recent, and *Type a path…*, M2b.19 below), History (Undo,
  Redo), Setups (Add setup, Remove setup), Tools (Add tool, the new tool's editor, and Show tool
  library, the library's node in the job tree, M2b.17);
* **Geometry**: Import (Import part… with the file dialog as its large button, *Type a path…*,
  "File in inches"), Parts (Show parts, which selects the job tree's parts, the number of parts,
  and where a part is moved, rotated, scaled and mirrored);
* **Toolpaths**: Add 2D (facing, profile, pocket, drill), Add 3D (Z-level roughing, raster
  finishing, waterline, once the job format has them, M3.10; the group shows only then), Order
  (Move up, Move down, Remove operation), Calculate (Calculate setup, only while the job has
  more than one setup, M2b.19 below);
* **Simulation**: Playback (Simulate, the 3D view's button under its name), Verification ("Open
  the Verify tab", the program node's button under its name, and whether the selected setup is
  verified);
* **Export**: Output (Export G-code… with the save dialog as its large button, *Type a path…*,
  whether export is locked and why, what the last export wrote).

The leftmost large button of a tab is its entry point, the action a user starts the tab with:
New job, Import part…, Add facing, Simulate, Export G-code…. The dialog buttons are those of
the files (M2b.5, below), disabled with the reason where no file dialog is. Every button's
tooltip names the action, says in a sentence what it does (`ribbon::what`), says why it is
disabled when it is, and names the commands it runs from the table of actions, or that it runs
none. Show parts and "Open the Verify tab" run none; Simulate runs `sim.stock`. The strip sits at the right end
of the tab row in a frame of its own: Calculate all and the job status with its icon. Every group of a tab is equally high, so the names line up; the groups stand in one
row of a fixed height, never wrapped, with icon-only buttons below 1100 px (M2b.8, below).
Tests (`ribbon_tests`): every tab shows its groups in order with their names in one line and
its entry point leftmost and large, with and without a job; every ribbon button says what it
does and its commands match the table; the tooltip shows them and the reason a button is
disabled; Show parts, "Open the Verify tab" and Simulate do what they say; the ribbon keeps its
height and its groups fit in one row from 800 px up (M2b.8).

**Built: ribbon slimming (M2b.19, UX-12, review R2–R5 and X2).** The ribbon holds the dialog
buttons only (Open…, Save as…, Import part…, Export G-code…). A typed path is behind the small
*Type a path…* beside them (`ribbon::path_popover`): a popover under the button with a hint,
the labelled field ("Job file", "Part file", "Output file") and the buttons that use the path
(Open and Save as, Import part, Export G-code; the same commands as their dialog buttons). It
stays open while the user types, and closes on a click outside, on Escape, and once its button
ran; the ribbon keeps its height. The UI harness opens it when a script types into one of those
fields or clicks one of those buttons (`ribbon::IN_POPOVER`), a step of its own, so the scripts,
agents and the byte-identical pocket script keep their labels. One action has one name: the
Simulation tab's playback is Simulate, as the 3D view's button; its report button is "Open the
Verify tab", as the program node's; the Toolpaths tab's Calculate setup shows only while the
job has more than one setup (with one, the strip's Calculate all is the same action). Both
places of Simulate and "Open the Verify tab" may be on screen at once; the harness clicks the
ribbon's (`ribbon::SHOWN_TWICE`). One button is in the accent at a time
(`Shell::ribbon_primary`), the next step of the job's state: New job while no job is open,
Import part… while the job has no part, Calculate all while an operation is out of date or not
calculated (not one whose calculation failed with nothing changed since), Export G-code… once
the active setup's program passed and nothing is out of date, none in between; a disabled
button is never in the accent. Tooltips, the start screen's too, say in plain words what the
action does first, then why it is disabled, its keys, and last, smaller and dimmed, the
commands it runs (D60 keeps them). "Verify a file", which only named the CLI command
`pathcraft-cli verify`, is gone from the Export tab until the app has the feature. Tests
(`ribbon_tests`): one accent button per state on every tab, none for a disabled one; each typed
path closed in the ribbon, reachable by its label in its popover, closed on Escape and after
its button ran; Calculate setup only with two setups; the tooltip's plain words above its
command; no "Verify a file"; the action test clicks every action (Calculate setup with a second
setup, Simulate on the Simulation tab).

**Built: the editors (M2b.4).** Each editor (`editors::fields`) shows its essential fields first,
in titled groups, and the rest under one collapsed "Advanced" section, last, whose header has an
accessibility label of its own ("Advanced operation fields", "… setup …", "… part …",
"… tool …") so editors shown side by side stay apart; egui remembers whether the user left it
open. A field the format requires is never under Advanced, except inside a choice made there
(a lead-in's radius).

* *Operations*: Operation (tool, name, enabled), Geometry selection (part, selection), the
  kind's own essentials (facing: stepover; profile: side, tabs; pocket: stepover, pattern;
  drill: cycle), Depth (bottom, step down, and the entry for profile and pocket), Feeds and
  speeds (spindle, cut, plunge). Advanced: the kind's other fields (facing's pattern, pass
  angle and overrun, and its geometry selection, which can only be all; profile's and pocket's
  direction; pocket's pattern angle; drill's hole diameters and R plane), Heights (top, the
  allowances), Feeds (ramp, lead) and Entry and linking (leads, retract). An editor shows only
  the shared fields its strategy reads (§3): a drill has no step down, allowances, entry, leads,
  ramp or lead feed; facing no wall allowance, leads or lead feed. A value a file holds for one
  of them stays as it is.
* *3D operations* (M3.10), the same groups: the geometry part is essential (a job may hold a
  drawing and a mesh), the selection, which can only be all, under Advanced. Z-level roughing:
  stepover (× Ø, at most 0.5) and pattern; Depth: bottom, step down and the entry (its levels
  measure room for a ramp or helix). Advanced: pattern angle, direction, Heights (top, both
  allowances), the ramp feed, retract; no leads (no waste side). Raster finishing
  (`dropcutter`): stepover (mm, required: the format has no default) and the optional slope
  limit; Depth: bottom only. Advanced: pattern, pass angle, both allowances, the ramp feed,
  entry, retract; no top or step down (the validator refuses them for a raster), no leads.
  Waterline: the optional slope limit; Depth: bottom, step down. Advanced: direction, flat-area
  levels, Heights (top, both allowances), ramp and lead feed, entry, lead-in, retract; no
  lead-out (a loop leaves up the axis, with no room measured for one). Shown defaults: the
  bottom of a Z-level or waterline is the part's lowest point, a raster's the stock bottom, a
  waterline's top the part's top, the slope 0 to 90. A preset fills a Z-level roughing's step
  down and stepover as a pocket's; raster and waterline take only its speed and feeds, since a
  finishing stepover or step down is chosen for the scallop it leaves (§3), not given by a
  preset.
* *Setup*: General (id for a new one, name), Stock and material, Coordinates (the origin and
  the work offset, the WCS register). Advanced: workholding, the safe heights, the part to verify against.
* *Part*: units, and its move (the last column of the transform, x y z). Advanced: the
  rotation, scale and mirror (the 3 × 3 linear part). Both are `Matrix` fields over columns
  of one matrix; one left at the identity where the part had none keeps it absent.
* *Tool*: identification, cutter shape, lengths, flutes and centre cutting. Advanced: the
  measured diameter, the max ramp angle and the feed presets (a `List` field: one group per
  preset, its material and its spindle speed, feeds, step down and stepover, added and removed
  with *Add preset* and *Remove preset n*, sent with *Apply tool*).

Every field has a one-line hint under it and a tooltip on its label, written from the job
model's meaning: what the field does, its valid range, and where a typical value comes from
(the tool maker's data for feeds), never a machining number. A quantity names its unit in its
label (`theme::UNITS`: mm, mm/min, rpm, deg, s, %, and "× Ø" for a stepover as a fraction of
the tool diameter); a count names none; the part's linear transform says in its hint that it
has none. An empty optional field shows the default it stands for: the format's own
(stepover 0.6 or 0.4, R plane 2, allowances 0), or the rule with the number where its source
is at hand: "¼ × tool Ø = 1.5" for a step down and "tool radius + 1 = 4" for facing's overrun
from the operation's tool, "stock top = 0" for the top from the 3D view's scene of the setup
(engine output), the rule alone without them. A test checks the rules against the strategies'
constants and every default against the job crate's.

**Defaults, never made up.** A new operation takes its spindle speed, feeds, step down (not a
drill, raster or waterline) and (for facing, pocket and Z-level roughing, as a fraction of the
effective diameter) stepover from its tool's feed preset for the stock's material; each such field says where its value came from while it holds
it ("from flat6's preset for aluminium"). When the user picks another tool, the fields still
empty or still holding the previous tool's values take the new tool's (or are emptied), and
what the user typed stays. Without a preset for the material the fields stay empty and
required, and the editor says so. A new setup asks for its material and its coordinate origin
(no default in the format: a required choice, "choose one"); its stock starts as a box whose
corners are typed, and its register as G54, the controllers' power-on work offset. A drawing's
bottom has no source at all: required.

**The tool library** (D58). Tools live in a persistent library in the user's configuration
directory, beside the job: each tool with its feed presets (spindle speed, feeds, step down,
stepover) per material. A tool added to a job is copied from the library into the job's tool
list, so a job stays complete on its own; a tool's values edited in a job can be saved back to
the library as its preset. A fresh installation starts with a few demo tools for testing. Their
presets are not made up either: each comes from a cited public source (published chip-load
and cutting-speed tables, worked through the stated formulas), recorded in `ATTRIBUTION.md`
like any asset (rule 8, never a vendor's tool library), and each is marked as demo data to be
checked against the tool maker's figures before cutting.

**Built: the tool library (M2b.25).** The library is a file of its own, `pathcraft.tools/1`
(`pathcraft_job::ToolLibrary`, §3): the tools, each the job's tool entry (`id`, the physical
`Tool`, its presets) with a `demo` mark and `notes`; T numbers may repeat (the job assigns
them). It is read with a cap of 1 MiB before parsing, at most 1000 tools and 64 presets a
tool, and checked with the job validator's own checks for a tool and its presets, every problem
at its pointer. The engine reads it (`tools.load`, from the stored text or a path, and without
one the demo tools, `pathcraft_job::demo_library`) and checks an edited one (`tools.check`, the
text to store), so the CLI and MCP use the same parser; the desktop app keeps it as
`tools.json` in the settings store of the recent files (M2b.5, `$PATHCRAFT_CONFIG_DIR`). The
logic is `pathcraft_ui_egui::tool_library`, apart from the inspector that shows it from the job
tree (M2b.17):

* *Start*: the stored library, or with none stored (or no settings store) the demo tools,
  stored with the first change. A library that is not text, larger than 1 MiB, not JSON, of
  another schema or with a bad tool is a start-up notice in the Messages tab and the library
  starts empty; the unreadable file stays where it is until a tool is next saved, which first
  keeps it as `tools-unreadable.json`. A store that cannot be written is `library_not_saved`
  and the library stays as it was; without a settings store the buttons that save say so.
* *Add to job* copies a library tool into the job's tool list (`job.edit`): its id, or the first
  free `<id>-2`, `<id>-3`…, its T number, or the next after the job's highest when the job uses
  it; its presets keep their demo marks, the tool's own mark and notes stay in the library. New
  operations then take their feeds from the copied tool's preset for the stock material as
  before (M2b.4), and the editor says "demo values: check against your tool maker's figures"
  beside the feeds a demo preset filled. A preset whose numbers the user changes and applies in
  the job loses its demo mark.
* *Save to library* saves a job tool, as applied, in place of the library tool with its id (the
  user's notes kept, a demo tool's mark and notes dropped) or adds it; *Save as preset for
  <material>* (the selected setup's stock material) saves the job tool's preset for that
  material as the library tool's, or adds the tool with that preset alone; *Remove from
  library* removes one. Each runs `tools.check` and then stores the text; one that would change
  nothing says so and runs nothing.
* *In the job tree* (M2b.17) the library is a node under Tools with its tools under it: a
  library tool's inspector shows its cutter, lengths, presets (each marked "demo values" where
  it is) and notes, *Add to job* and *Remove from library*; a job tool's shows *Save to
  library* and *Save as preset for <material>* above its editor, each disabled with the reason
  where it cannot run.
* *The demo tools* (`crates/job/src/demo_tools.rs`, `ATTRIBUTION.md`): a 3 mm flat end mill
  without presets and 6.35 mm (1/4 in) two-flute carbide flat, ball and bull-nose R1 end mills
  with presets for aluminium and acrylic, from two public-domain US government manuals,
  *TC 9-524 Fundamentals of Machine Tools* (US Army, 1996) and *NAVEDTRA 12204-A Machinery
  Repairman* (US Navy, 1993). Spindle speed n = Vc · 1000 / (π · D) at the low end of the
  source's carbide cutting speed (aluminium 800 sfpm, TC 9-524 Table 8-1 doubled for carbide;
  plastics 500 fpm, NAVEDTRA chapter 3), raised to 8,000 rpm, the generic machines' least
  speed, where it falls below (the cutting speed stays inside the source's range); cut feed
  vf = n · z · fz with the low end of TC 9-524 Table 8-3 for aluminium (0.003 in) and NAVEDTRA
  Table 7-4 for plastic (0.007 in); plunge the advance of a high-speed twist drill of the same
  diameter (TC 9-524 Table 4-4: 0.005 in per revolution at the low drilling speed); step down
  0.25 × D and stepover 0.4 × D, the format's own defaults; each rounded down. The 3 mm tool has
  no presets (the tables cover cutters from 1/4 in and warn that small end mills need lighter
  feeds), wood and MDF none (no public-domain or openly licensed chip-load table was found), and
  there is no demo drill (no drill cutter yet, M5). Every tool and preset is marked demo data.
* *Tests*: the format's round trip and malformed, oversized and wrong-schema files
  (`crates/job/tests/tool_library.rs`), demo tools copied into a job that validates on both
  generic machines; the commands and `demo_presets_follow_their_sources`, which works every
  demo preset out again from the sources' values (`commands/tools_tests.rs`); in the shell
  (`tool_library/tests.rs`) the demo tools on a fresh installation, the library kept and read
  back, unreadable libraries as notices and kept before they are replaced, a failing store, a
  copied tool feeding a new pocket, a preset saved back; the app's library in its
  configuration directory; and the actions in `every_ui_action_maps_to_a_registry_id`.

**Invalid values marked before anything is sent.** Once every field reads as its type, the
editor builds the job as the edit would leave it (the value at its place; a new operation
without an id gets one no other operation has, as the engine would) and runs `job.validate` on
it through the shell's `Dispatch`: the job validator the engine runs on the edit itself, with
the same machine library, so the editor and the engine never disagree and there is no second
set of rules in the UI. Each problem whose pointer lies inside the edited value is marked
beside the field that shows it (`Form::mark`, by `Form::field_key`: the field of that pointer,
the choice of a variant there, the first part of a point there, or the closest field above),
with the validator's message (prefixed with its code when that is not `invalid_value`). The
same problems go to the Messages tab (M2b.3, below) in the editor's scope: one `invalid_job`
message for the apply, and under it each problem with its code and its place in the job as the
edit would leave it (`Location::Job`, as `job.edit` would report it); a marked one is linked to
its field, so *Locate* focuses the field its mark is beside, and one outside the edited value
(an operation still naming a renamed tool) is listed there only, *Locate* opening the editor
that holds it. A collapsed Advanced section opens by itself while a field in it is marked,
whether by the validator or by *Locate* (`Form::has_error`, one rule for both). Nothing is sent
while there is a problem; otherwise the edit follows. So *Apply* and *Add* run `job.validate` and then their
edit command (the action table says so, and the Commands tab shows both); an unchanged form
sends neither.

Tests (`editors::tests`): every field of every editor has a hint, a tooltip and its unit, and
no required field hides under Advanced; each editor shows its essential fields above its
collapsed Advanced section, which opens on a validator problem inside it; the shown defaults
follow the format's rules and drop the number without a source; a new pocket takes its tool's
preset for the material, follows the tool chosen and keeps typed values, and stays empty
without a preset; a new setup asks for material and origin; and on a table of 28 values
(operation, setup, tool and part fields, inside and outside Advanced, machine limits, a
problem reported at another field, one outside the editor) the fields marked and their messages
are exactly those of `Job::from_json` with the repository's machine library, nothing is sent
while there is a problem, and a valid value is sent; a second table of 12 values does the same
for the 3D operations (stepovers in both units, slope limits, their allowances and step down),
and a table of every operation kind names the shared fields its editor shows, essential and
under Advanced.

**Built: editor ergonomics (M2b.20, UX-13).** Every editor (`Shell::form_ui_with`: the
inspector's editors of the job tree's operation, part, tool and setup nodes, a setup's stock,
origin, workholding and clearance nodes included, and those of a new operation, setup and
tool) ends in a footer: a line that says whether the form has unsaved changes, then *Apply*
(or *Add*), *Revert* and the cancel button of a new item. The inspectors that hold no form
(the machine, whose choice applies at once; a library tool; the groups of tools and parts; a
program) have the same heading and nothing unsaved, so no footer. The footer keeps its room after the form; while that place
lies below the view of the scroll area the editor is in, it is drawn at the bottom of the view
instead, over the fields, with a line and a shadow along its top and no click through it, so
the buttons stay in view however long the editor is (the last frame's height is kept for the
room); a field given the keyboard focus under it scrolls up above it. *Revert* (its label the
editor's own: "Revert operation", "Revert new tool"; its icon alone in a panel narrower than
290 points) loads the form again from the job and runs no command (`actions::LOCAL`). A form
has unsaved changes while its values differ from those it was loaded with (a new operation's
preset values count as loaded); the editor's heading then carries a mark ("● unsaved"). An
apply that changes nothing (6.0 typed for 6) loads the form again, so the mark goes. Enter in
a field applies as before (M2b.14), the footer in view or not.

Values are checked on leaving a field (review E4): when a text field loses the keyboard focus,
or a choice or switch changes, and the values differ from those last checked, the form is
read; a field that does not read as its type is marked once the user changed it (an empty
field of a new item is not wrong yet), and once every field reads, `job.validate` runs on the
job as the edit would leave it, the check *Apply* runs, and each problem is marked beside its
field, a problem elsewhere in the job counted in the footer. So it runs at most once per
change, never on a frame alone, sends no edit and leaves the Messages tab to *Apply*, which
still checks for itself. It is a command like every other, in the Commands tab (D60); the
action table lists it as `actions::ON_LEAVE`, which may follow any step, and
`Shell::checks_on_leave` names its places in the log. While a field does not read, the
validator's marks stay on the fields not changed since. A new operation is checked by the
validator only once its required fields are filled, since the job format does not parse
without them.

A stepover shows in both units (review E5): a fraction of the tool diameter (facing, pocket,
Z-level roughing) also in mm, and a raster's stepover in mm also as a fraction, from the
operation's tool's effective diameter, live on the line under the field ("0.4 × Ø = 2.4 mm",
"1.2 mm = 0.2 × Ø", "default 0.4 × Ø = 2.4 mm" for an empty one); without a diameter there is
none. Nothing is cut short (review E2): labels wrap, units have their column, a choice too
long for its field wraps in it, a default too long for a field is shown whole under it
("Empty: ¼ × tool Ø = 1.5") with "default" in the field, and a part of a point too narrow for
"required" shows none. The theme notes any text it draws cut short (`theme::take_cuts`).

Tests (`editors::tests::ergonomics`): *Apply* and *Revert* stay in view in the pocket's editor
with its Advanced section open at 800 × 600, at the form's top (with fields below them) and
its end, and *Apply setup* in the setup's inspector; the mark and *Revert* (no command; the value
back), an apply clearing the mark, an unchanged value ("1.50" for 1.5) too; Enter applies a
field at the form's end at 800 × 600; leaving a field marks a stepover of 1.5 beside it with
one `job.validate` on the inline job, none more on leaving again or on frames, no edit sent and
nothing in the Messages tab, a value that does not read marked without a command, both marks
gone once corrected; a new operation's empty required fields stay unmarked; the stepover in
both units for a pocket (typed, and its default) and a raster and a Z-level roughing; and no
label, unit, choice or default cut short in any editor with its Advanced section open at
1280 × 800 and 800 × 600, with the detector shown to see a cut. The snapshot screen
`editor-changed` shows the footer and a marked value.

**Built: the control channel (M2.7).** `pathcraft --control <port>` lets an agent drive and look
at the running app over a local socket: `command.run` (a registry command through the same
guarded `Dispatch` as a UI action, logged in the Commands tab like one), `ui.state` (tabs,
setups, notices, the command log, the open job) and `ui.screenshot` (a PNG of the next frame,
from eframe's viewport screenshot). The protocol is in [control-protocol.md](control-protocol.md):
line-delimited JSON on `std::net::TcpListener`, bound to 127.0.0.1 only and off unless the flag
is given; every connection starts with `hello` and a token the app prints on stdout (or takes
from `$PATHCRAFT_CONTROL_TOKEN`), because any local program or web page can reach a loopback
port. Lines are at most 16 MiB, connections at most 4, and malformed requests get errors. The
socket threads hand requests to the UI thread through a bounded channel
(`pathcraft_ui_egui::control`) and wake it with `request_repaint`; the UI thread runs them at
the start of a frame, before its widgets, in arrival order, so they never interleave with a UI
action. When the window closes, the app closes the connections and joins every thread.

**Built: the 3D view (M2.4).** `pathcraft_ui_egui::view3d` draws the central region from
`view.scene` (§9), which the shell runs with `session: true` for the selected setup through
its `Dispatch` like every action, so it is in the Commands tab. The shell runs it before
drawing the view after the job changed (every edit, undo and redo reads the job again,
`view_stale`), after a Calculate, and when another setup is selected; not on every frame, and
there is no button for it (M2b.21, below). Without an open job it is not run: the view shows "No job open" and no canvas; a job
without a setup shows its parts (M2b.10, below). Any error, and a result that does not
decode, is shown in the view. The work is split so that only drawing needs a
GPU: `scene` decodes and checks the result (bad base64, wrong lengths, NaN or infinite
coordinates, triangle indices past the vertices, unknown classes and counts beyond the caps
are errors, never a panic or a partial scene), `buffers` builds the vertex and index bytes and
the palette, and `camera` holds an orthographic orbit camera about a target, Z up: drag to
orbit, right or middle drag (or shift-drag) to pan, scroll or pinch to zoom about the pointer,
double-click or *Fit* to fit part, stock and toolpath, and the standard views Top, Front,
Right and Iso. Positions are stored relative to the scene's centre and the view-projection
matrix is computed in `f64`, so `f32` vertices keep their precision anywhere on the table.
Toolpath segments are coloured by class from a palette in the uniforms (rapids red, cuts
blue, plunges yellow, ramps orange, lead-ins and lead-outs green, links violet, drilling
pink); the legend lists each class with its segment count and hides or shows it by changing a
mask, never the buffers. Parts are flat-shaded with a headlight, the stock is drawn as its
edges, drawings as lines. The GPU side (`view3d::gpu`, feature `wgpu`, which the app enables)
is an `egui_wgpu::CallbackTrait`: it renders into an offscreen colour and depth target the
size of the view, so the app needs no depth buffer from eframe, and copies it into egui's
pass. wgpu reports validation and out-of-memory errors through error scopes, which the view
shows instead of letting wgpu's default handler panic. Zoomed out, a long toolpath has many
segments per pixel: from 50 000 segments on, three coarser index lists (Douglas–Peucker within
runs of one class, tolerances of 1/800, 1/3200 and 1/12800 of the scene's radius) stand in
for the full one while their tolerance is under half a pixel, so the picture differs from full
detail by less than a pixel and no colour changes.
Measured on the container's software renderer (Mesa lavapipe on 4 CPU cores, no GPU) with
`examples/view3d_bench.rs` and 1 M segments: preview and encoding in the engine 0.23–0.30 s,
decoding 0.15–0.19 s, buffers with levels of detail 0.11–0.14 s, upload 0.05–0.12 s; frames
at fit-to-part 30–32 ms (1280 × 800) and 51–58 ms (1920 × 1080), full detail 110–190 ms; the
whole egui frame with the view 43 ms. The frame rate on the CI reference GPU is not measured
yet (roadmap, "Open").

**Built: the bottom panel, the status bar and export (M2.5).** The four rules below are kept
from what the engine returned for the selected setup's last Calculate; the UI judges nothing:

* *Verify tab* (`bottom_panel`, `findings`): the findings of the last calculation grouped as
  blocking, warnings and info (collapsed), then by operation and kind (M2b.12, below), and a
  heading with the verdict, the coverage and the counts. They come
  from the oracle's report (each finding with its file, line and point in the setup's WCS) and
  from the pipeline's diagnostics (generation warnings such as `unreachable`, which point into
  the job); a diagnostic that repeats a report finding is listed once, from the report, and
  one that does not decode is listed with its raw text. Kinds with more findings than the
  report lists (it keeps the worst 20 of each) say how many more it counts. `job.run` hands out
  neither the text nor the report of a program the oracle failed (`verified.rs`), so after
  `verification_failed` Calculate runs `sim.render_png` (`size: 1`) on the same setup, which
  reports on failing programs too, for the findings' points; it is in the Commands tab like
  every command. *Locate* selects the finding's operation in the job tree, centres
  the 3D view on its point and marks it with a ring (`View3d::look_at`; the view keeps its
  orientation and zooms in to at most a quarter of the scene), opens playback paused at the
  finding's step (M2b.13, below), and makes its line the G-code tab's current line, opening
  that tab when the line is all it has. *Acknowledge* marks a
  warning; it stays listed, dimmed. The findings stay while the job is, for that setup, the job
  that was calculated (machine, parts, the setup with its operations, their tools); after any
  other change the tab says that the job changed and how many findings that calculation had,
  and an undo back to the calculated job shows them again with their acknowledgements.
* *G-code tab*: the posted program of the last calculation of the selected setup, one tab per
  tool file (`T1 (n lines)`), read-only, line numbers, drawn row by row so long programs stay
  fast; it says when the job changed since. A failed calculation has no program to show. The
  current line is highlighted and scrolled to; `Shell::set_gcode_line(file, line)` is the hook
  playback keeps in step (M2.6), and clicking a line makes it current.
* *Commands tab*: every command the shell ran as its CLI call and its MCP `tools/call` params
  (`{"name": "job_run", "arguments": …}`), each with Copy and Copy MCP, and Copy all (the
  whole log as CLI calls, one per line); errors beside their command.
* *Status bar* (`status_bar`): units (mm), the part's and the stock's bounding boxes in the
  setup's workpiece frame (from `view.scene`; size and extent), the machine (id and name, from
  the library or the inline machine), its controller dialect and axes, and the export state
  with the reason when it is locked. The control channel's `ui.state` has the same items
  (`status_bar`), in that order; the bar shows them in fixed slots, the export state first
  (M2b.8, below).
* *Export* (ribbon, Export tab): an output path and **Export G-code**, which runs `job.run`
  with `session: true`, the setup and `output`, the engine's only G-code write path: it
  generates, posts and verifies again and writes only files the oracle passed (one per tool,
  `out.T1.nc`, … for split jobs). The UI writes no G-code itself. The action is locked, with the
  reason beside it and in the status bar, while the setup is not calculated, has no enabled
  operation, or its last calculation failed or has a `block` finding; a setup with an operation
  out of date or a job that differs from the calculated one asks to recalculate first (D61,
  M2b.23, below). Because the job is then the calculated one
  and the pipeline is deterministic (§10), the files written are the program the G-code tab
  shows; the export compares their sha256 with it and reports a difference as an error.
  Verifying a foreign file is `gcode.verify` from the CLI or MCP; the Export tab names it
  (roadmap, "Open").

**Built: simulation playback (M2.6).** The 3D view's *Simulate* button (enabled once the
selected setup has a toolpath) runs `sim.stock` (§9) through the shell's `Dispatch`, with the
path, for the selected setup, and the playback bar appears over the bottom of the canvas
(M2b.22, below): a timeline split by operation, *Start*, *Back*, *Play*/*Pause*, *Forward*,
*End*, the speed (1 to 2000 steps per second), *Simulated stock* and *Close playback*, with the
step, its operation, file and line, and which step the shown stock is for. It starts at step 0,
the stock before the first move. While it is open the view draws, instead of the preview,
the program as the oracle read it up to the current step (rapids red, feeds blue), the tool's
outline at the current pose about its own axis (rule 7), and the oracle's stock as a height
field through the cell centres: uncut stock sand-coloured, cut stock blue from the bottom to
the top as `sim.render_png` colours it, the stock's sides uncut, squares without material
left out. The view asks for at most 256 K cells (`max_cells`). Every stock comes from
`sim.stock` without the path, a batch of steps per call (`at` and `at_many`, at most 16 and
at most the result's `max_stocks`), and the view keeps the stocks it got (`StockCache`, at
most 48, the farthest from the position dropped first) and shows the latest kept at or before
the position, so stepping and playing show the oracle's stock without a request per step.
Paused, once the position has rested 0.15 s on a step without a stock, it asks for that step
and the steps around it, nearest first (Back and Forward then find theirs); playing, once no
stock is kept for the next `gap` steps, it asks for every `gap`-th step ahead, `gap` chosen so
that 16 stocks cover what playing moves on between two requests (at most every 0.25 s and
never more often than four times what the last request took), so the shown stock changes
every `gap` steps. A command runs on the UI thread and holds the frame (egui's clock measures
it; no wall clock is read), so once a request has taken more than 1 s stocks are asked for
only on *Refresh stock* (a batch around the position), the kept ones are still shown, and the
bar says when the stock shown is for another step than the tool. The work is split as for
the view: `view3d::playback` decodes and checks the results (bad base64, wrong lengths, NaN or
infinite numbers, unknown classes, steps out of order, file indices past the files, line 0,
grids beyond the cap, a batch that does not hold every step asked in order are errors, never
a panic or a partial playback), holds the `Player` state machine, the `StockPolicy`, the
batch rule (`stock_batch`) and the cache, and builds the vertex data; `gpu` draws it
with a stock pipeline (`vs_stock`/`fs_stock`), the path as a prefix of one index list, and the
tool from a small buffer rewritten each frame. A Calculate, another setup, or a scene without a
job ends the playback; a stock for another step or another program than the one shown is
refused and said. `Shell::current_line()` (and `View3d::current_line()`) returns a `PlaybackLine`: the
setup, the file (an index into that setup's `job.run` files, with its report name `T<n>` and
tool) and the 1-based line of the last step run, `None` without playback or before the first
step; whenever it moves to another line of the selected setup, the shell makes it the G-code
tab's current line (`Shell::set_gcode_line`, M2.5), so the tab follows playback.

**Built: the Messages tab (M2b.3).** `pathcraft_ui_egui::messages` replaces the message line
under the ribbon. Every action that runs commands starts a *scope* (what it works on: the job
file, Undo and Redo, an editor by its key such as `op:pocket` or `new-tool`, the import, a
drop of files, a setup's calculation or export), and every error, warning and note its commands return goes to
the tab: a command's error first, with the problems it carries (each problem of `invalid_job`)
listed under it, then the diagnostics of a result, a diagnostic that does not decode kept with
its raw text. A failed verification is one message pointing to the Verify tab, whose findings
are not repeated; the other failures of a calculation come with their diagnostics. The shell's
own problems have codes of their own (a field that does not read as its type, `invalid_field`,
or a required one left empty, `required_field`, one message per field under one summary of the
apply when there are several, M2b.11; nothing to apply; export locked or without a path; start-up problems;
the file actions' problems, M2b.5 below)
with explanations beside the engine's (`messages::UI_EXPLANATIONS`, tested to cover
`messages::code::ALL`). Each row shows the severity, the code's title, where it came from, the
code and message with its place, and the explanation with what to do, as a `theme::notice` in
its severity's colour; the Verify tab's findings have the same explanation as their tooltip.
The tab carries a `theme::Badge` with the current errors and warnings (`theme::tab`), and a new
error shows a toast (`theme::notice` in an `Area`) over the 3D view's top right corner for 6 s
of the UI's clock (*Show messages* opens the tab, which ends it). **Locate** goes where a message
points: a pointer into the job (`Location::Job`, or a file pointer into the open job) opens the
editor of the setup, operation, part or tool it names, selecting it (and its setup), and the
form focuses and scrolls to the field and marks it with the message (`Form::locate`: the field
of the pointer, the choice of a variant there, the first number of a point, or the closest field
above, the lookup the validator's marks use; a section adds no pointer level, and a collapsed
"Advanced" section holding the field opens, by the rule that opens it for a validator problem,
M2b.4); an item the current job lacks, in a rejected edit's job, is the new one of the editor
the message came from; `/machine` is the job tree's machine node; a file that is a part's source
selects the part; an operation, a G-code line (the G-code tab, `Shell::set_gcode_line`) and a
point (`View3d::look_at`) as their names say. **What clears a message** (`messages` module
docs, tested): the next action moves the notes (`info`) of earlier actions to *Earlier*; the
next run of the same scope moves that scope's errors and warnings there (a calculation of `top`
replaces the last calculation of `top`'s, an apply of an editor its last apply's); opening or
creating a job moves everything of earlier actions but the start-up problems; *Clear messages*
moves all. Errors and warnings of other scopes stay. *Earlier* (collapsed) keeps the last 500
and says how many older ones it no longer holds, and one action lists at most 200, with one
more message counting the rest, so nothing goes without a trace. Commands an agent runs over
the control channel answer the agent and add no message; `ui.state` has the tab
(`messages`: counts, current and earlier messages with their explanations and whether they can
be located, the toast).

**Built: plain-language messages (M2b.11, UX-4).** Each message is a card: a headline (the
code's title, or the shell's own such as "Required: Tool name"), its cause in plain words
(`engine::explain::cause`, above), one button and what to do beside it, and a folded
*Details* section with everything else (the message as reported with its place, the code, the
command, the scope, the field, the code's meaning when the cause is the message), so nothing is
dropped. The button goes where the message points (*Show field*, *Show machine*, *Show G-code
line*, *Show in 3D view*, *Show findings*: what *Locate* did); a message that points nowhere
copies its details for a report (*Copy details*). The root cause comes first: an error with one
problem listed under it (the owner's `.stp` case: `invalid_job`, and under it `parse` at the
params' patch) is shown as that problem, the summary folded into its details; with several, the
summary card is followed by one card per problem, and its button goes to the first. The toast
tells the root cause and how many more problems there are, and the badge counts problems, not
their summaries. An editor's apply that finds several fields empty or unreadable is one
`fields_to_fix` summary naming them, with each field under it, an empty required one as
`required_field` ("Required: <label>", finding E6). A field marked by *Show field* carries the
cause. A part dropped or imported while no job is open is read (`part.import`) before the new
job is started (`job.new`, then `job.edit`), so a file that cannot be read leaves no empty job
behind (finding M8, listed under UX-16 but done here with the import messages). `ui.state` gives
each message's `headline` and `cause` and the toast's `more`.

**Built: readable verification (M2b.12, UX-5, D57).** The Verify tab's heading is the verdict
in words and colour (`findings::Verdict`):
* "passed", green, only when nothing warns;
* "passed with N warnings" in the warning colour while any warning stands, a leftover
  (`unexpected_leftover`) among them, acknowledged or not;
* "failed with N blocking findings", red;
* "not verified (code)" when the calculation stopped before the oracle.

N is the report's count (`counts`: every finding, listed or not), not the 20 per kind it lists.
Under the heading are the coverage and the counts per severity. The findings are grouped by
severity, then by operation in run order, then by kind. Each group heading names the kind's
title, the operation (`id · kind · tool`) and the count: "Gouge into the part · pocket · flat6
(20)". Some findings belong to no single operation, such as material left after the whole
program or a finding at the program's start; their groups say "whole program". A kind's
findings that the report counts without listing them say "not listed", as their operation is
not known. Under each heading are:
* one sentence on what the kind means for the part (`findings::PART_EFFECTS`: the oracle's
  codes, tested to cover `oracle::report::code`, and `unreachable`; other codes use their
  explanation's meaning);
* the findings, worst first as the report orders them, each with *Locate* and, for a warning,
  *Acknowledge*;
* how many more the report counts.

An oracle finding's operation is the one whose lines hold its line: `job.run` and
`sim.render_png` return the lines each operation wrote (`ops`, §9), for a failing program too.
Each finding shows its message with numbers at 0.01 (`explain::display_text`, M2b.11:
`416.00000000000006 mm²` is `416 mm²`) and where it is (X, Y, Z at 0.01, the line of its
file). Its tooltip keeps the finding as reported, unrounded, with its code's explanation.

This is presentation only:
* no finding is hidden;
* the groups' counts add up to the report's (tested);
* acknowledged warnings stay listed, dimmed;
* *Locate* works as before, and for an oracle finding it now also selects the operation;
* the oracle's report is unchanged.

Export needs no acknowledgement for a warning (D57) and stays locked by a blocking finding. The
strip and the status bar use the same words for the same state:
* the strip: "all N operations up to date · last result: setup top passed with 42 warnings",
  its icon and colour following the job's verdicts;
* the status bar: "Export: setup top passed with 42 warnings" in the warning colour, or
  "Export locked: setup top failed with 202 blocking findings";
* the Export tab: "Ready: setup top passed with 42 warnings".

`job.run`'s `verification_failed` message counts the blocking findings the same way.

**Built: failed verification in the view (M2b.13, UX-6, review findings M4 and V4).** A
calculation that fails leaves no preview in the session: `job.run` keeps the program before
it, so `view.scene` returns an older program for that setup. The view never draws it: for a
setup whose last calculation failed, the shell drops the toolpath from `view.scene`'s result
before the view loads it (`failed_view`), so no stale passing path stands beside a failure.
What is drawn instead comes from what the engine already keeps (no new command):
* *The failing program.* `job.run` keeps a failing program for playback, so after
  `verification_failed` Calculate runs, after `sim.render_png`, `sim.stock` on it once (with the
  path, at the view's `max_cells`), as Simulate would, and keeps the result with the
  calculation. The view draws its path, as the oracle read it, dimmed towards the background
  (`view3d::failed::dim`, 35 % of the colour; in the palette, so no buffer is rebuilt) and
  over the part and the stock (a line pipeline without the depth test: a gouge lies inside the
  part, which would hide it; a failing program's playback draws its path and tool so too), and a
  diamond at each blocking (red) or warning (amber) finding's point while the job is the one
  calculated, the marks the Verify tab lists. A row above the canvas says what it is ("Program
  that failed verification, drawn dimmed: N segments · M findings marked"), and the canvas's
  strip says that it failed and that *Locate* plays it back (M2b.10's empty state). Simulate
  plays it. A `sim.stock` that fails, or a result that does not decode, is said above the
  canvas, never drawn. The strip counts the failed operations apart from those out of date
  ("1 of 1 operations failed", in the error colour).
* *Locate* on an oracle finding (the Verify tab's, and a message's *Show in 3D view* at a
  finding's point) opens playback paused at the finding's step with the tool shown: the step
  that runs its line (`SimData::step_of_line`; for a line without a move, the step before it),
  or the last step for a finding of the whole program. A failing program plays from the result
  Calculate kept, a passing one as Simulate starts it (`sim.stock`); the oracle's stocks at and
  around the step are asked for at once (one `sim.stock` without the path), so the stock shown
  is the one at the tool. The view still centres on the point and rings it, the G-code tab
  shows the finding's line, and closing the playback shows the dimmed program again.
* *Out of date.* While the job differs from the one a setup was calculated with (the
  out-of-date marking, `calc_current`), its toolpath, a failing program's too, is drawn
  dimmed, without the findings' marks, and the canvas's strip says "Out of date: the job
  changed since this calculation" with *Calculate this setup*. An undo back to the calculated
  job, or calculating again, draws it in its colours.

The oracle's paths and findings are unchanged: the view shows what `sim.stock` read and where
the report put each finding. Tests (`failed_view_tests`, `view3d/failed/tests.rs`): a failing
calculation drawn dimmed with its marks and no older passing path, *Locate* and *Show in 3D
view* into playback at the finding's step with the tool and its stock, a passing program's
warning located the same way, an edit dimming the path until it is calculated again; Calculate,
*Locate* and *Show in 3D view* in `every_ui_action_maps_to_a_registry_id`.

**Built: the simulation bar (M2b.22, UX-15, review findings S1 and S2).** The playback's
controls sit in a bar over the bottom of the 3D view's canvas instead of the rows above it, so
the canvas keeps its least size and the bar never wraps into the rows (`View3d::playback_bar`,
`view3d::timeline`):

* *Timeline*: the program's steps across the bar, split by operation in run order. The parts
  are `job.run`'s `ops` (the lines each operation wrote, M2b.12), kept in the Verify tab's
  report (`VerifyReport::runs`) and handed to the view with the operations' names as the job
  was calculated (`rough · Pocket`, after the operation's name when it has one;
  `Shell::timeline_source`, on every `view.scene`). A step belongs to the operation whose lines
  hold its line; the post-processor's moves before, between and after the operations belong to
  none and are drawn grey. Each operation's span carries its name inside it where it fits and
  as its accessibility label; what has run is drawn in full colour, the rest dimmed, the step
  shown as a line. The oracle's findings other than notes that name a line are marked at the
  top edge at the step that runs that line (`SimData::step_of_line`, M2b.13), blocking ones in
  the error colour, warnings in the warning colour; the tooltip names the span under the
  pointer and up to five findings within 4 points of it. A click or a drag anywhere on it moves
  the playback to the nearest step (`timeline::step_at`); playing goes on from there.
* *Controls*: *Start*, *Back*, *Play*/*Pause*, *Forward* and *End* (icons with their names in
  their tooltips; *Play* shows its icon alone below a bar width of 480 points), the *Speed*
  choice in words (1 step/s to 2000 steps/s), *Simulated stock* and *Close playback* at the end
  of the timeline. The step slider and its "Step" label are gone; the button one step on is
  *Forward*. The Left and Right keys step back and on while no widget has focus (`SHORTCUTS`,
  as Space plays and pauses).
* *Status*, one line cut at the bar's width with the whole of it in its tooltip: "Step 167 of
  181 · outline · Profile · T1 line 178 · Stock after step 167", "Stock after step 94
  (updating)" in the warning colour while the stock shown is for another step, with *Refresh
  stock* (was *Update stock*) when stocks wait for the user, and "This program failed
  verification" for a failing program.
* *Start at step 0*: *Simulate*, *Play back* and Space ask `sim.stock` for the stock at step 0
  (`at: 0`), so playback opens on the stock before the first move, not on the final stock.
  *Locate* still opens at the finding's step.

The bar is laid out at the height it took the frame before (a frame that finds another height
is laid out again, `request_discard`) and takes the pointer over its whole area, so the canvas
neither orbits nor picks through it; the scene is painted under it but after it, so a step the
bar moved is drawn in the same frame. The playback state machine (`Player`) and the stock
policy are unchanged. Tests: `view3d/timeline/tests.rs` (spans follow the operations' lines in
one and two files, another setup's source splits nothing, marks at their lines' steps,
positions to the timeline and back), `playback_tests` (`the_timeline_splits_the_program_by_operation_and_seeks`
on a job of two operations: one span per operation in run order holding exactly the steps on
its lines, a click on the second operation's span goes to the step under the pointer;
`the_speed_is_chosen_and_the_arrows_step`; playback opening at step 0), the findings' marks in
`locate_opens_playback_at_the_findings_step`, and `layout_tests`; the snapshot screen
`playback` shows a pocket and a profile played back to a step of the profile.

**Built: preview readability (M2b.21, UX-14, review findings V1, V3, K3 and V5's fit).** The
calculated toolpath reads at a glance, and every choice below is a mask in the view's uniforms:
no buffer is rebuilt and no command runs.

* *View buttons with their names*: *Fit*, *Top*, *Front*, *Right* and *Iso* show their icon
  and their name where the row above the canvas is at least `view3d::VIEW_LABELS_MIN` (560
  points) wide (from about 1200 points of window width up, the side panels at their default
  widths); narrower, as at 800 × 600, the icon alone, the name its tooltip's first words and
  its accessibility label (M2b.8's compact rule).
  Each tooltip says what the view looks at in the setup's frame ("Front view: looking at the
  X–Z plane from the front (−Y)") and its key.
* *One operation in focus* (`view3d::OperationFocus`): the legend's *Operations* choice (shown
  for a toolpath of two or more operations) picks *All operations* or one, then *Dim the
  others* or *Hide the others*; an operation's row in the job tree has the same in its menu
  (right-click: *Show only this operation*, *Dim the other operations*, *Show all
  operations*). Each toolpath vertex carries, beside its move class, the slot of the operation
  whose block of the preview made its segment (`buffers::line_code`: the class in the low 4
  bits, the slot above; `SceneBuffers::ops` names the slots with their segment counts), and the
  line shader hides or dims (to `failed::DIM` of its colour, towards the background) a
  segment of another operation (`buffers::shade` is its rule, which the tests count with).
  Lines of no operation (drawings, the stock, a playback or a failing program, which are drawn
  whole; the playback's timeline splits them by operation) are never touched. The levels of
  detail simplify within runs of one class and one operation, so the mask means the same at
  every level. With the others hidden, their segments are not picked either. The focus stays
  over an edit while the toolpath still has the operation, and goes with another setup.
* *Dashed rapids* (K3: not by colour alone): the line shader drops the fragments of a rapid,
  the preview's and the playback's (`buffers::dashed_mask`), in the off part of a 9-point
  period (60 % drawn), measured on screen from the segment's first vertex (passed flat), so the
  dashes look the same at any zoom along any segment, with no vertex added and on the software
  renderer too. The legend draws a sample of each class's line before its checkbox, the rapids'
  dashed; their checkbox hides them as before.
* *Fit after the first calculation*: when a setup is calculated for the first time in the job
  (`Workspace::fit_pending`), the view fits the part, the stock and the new toolpath once, as
  the scene with the toolpath loads; later calculations and edits keep the camera where the
  user put it.
* *No Reload view*: the view reloads by itself after every change of the job, a calculation
  and another setup (above). A placement that cannot work its part out says to try again once
  the view shows the part.

Tests (`view3d/readability_tests.rs`): the operations as a mask with each operation's segments
counted shown, dimmed and hidden (with the legend's class mask too), the stock untouched; no
simplified segment of a level of detail spanning two operations; a calculated two-operation job
put in focus from the legend and from the tree's menu, counted, with no command run, the same
buffers and no pick of a hidden operation; the rapids' checkbox hiding and showing them; the
view buttons with their names at 1280 × 800 and icons alone at 800 × 600; the fit after the
first calculation and none after the second; the view reloading after a calculation, an edit
and an undo with no *Reload view*. `gpu` checks the uniform block's new fields;
`every_ui_action_maps_to_a_registry_id` opens an operation's menu and works its three entries;
the snapshot screens `operation-dimmed` and `operation-alone`.

**Built: the scripted UI tests (M2.8).** `pathcraft_ui_egui::actions` lists every action that
runs commands: the label of its button (or of the machine choice) and the registry ids it
runs, `sim.render_png` and `sim.stock` after a failed verification marked as such (M2b.13). Beside them it lists the
buttons that only open an editor, the playback bar's controls (they move the step shown; while
a playback is open the shell follows it with `sim.stock` without the path, the "follow"), and
the buttons that run nothing (list rows, the view's and the bottom panel's own buttons, egui's
window controls; tabs are the `RibbonTab` and `BottomTab` lists, and the job tree's rows and
fold buttons `job_tree::is_tree_label`). The ribbon's
tooltips come from that table. The harness's `Script` drives the shell by label (click, type,
choose, a button by role where another widget shares its label, frames for a playing playback) and
records the commands each step ran; `harness::build_pocket_job` builds the M1 pocket job
(corpus 07) from a new job with it. Two tests close the M2 exit criteria that need a script:

* `the_scripted_ui_builds_the_pocket_job_byte_identical_to_the_cli`
  (`apps/pathcraft-cli/tests/ui_script.rs`): the shell, on real files, builds the job,
  calculates and exports it through the Export tab and saves the job; the real
  `pathcraft-cli run` on the corpus job, and on the job file the UI saved, writes the same
  bytes, which are also the corpus golden.
* `every_ui_action_maps_to_a_registry_id` (`crates/ui-egui/src/action_tests.rs`): a script
  works every action of the table (with a calculation that fails verification, and a
  playback) under a recording `Dispatch`. Each action runs exactly the commands the table
  names, besides the reads `job.get` and `view.scene` and the playback's follow; every other
  step runs only those; every id is in `command.list`; every button shown is in one of the
  lists, so a new one must be classified; every command reached the engine through the
  `Dispatch` and is in the shell's log as it ran; and replaying the log in a fresh engine
  returns every result again (jobs, programs, reports, stocks, errors) and writes the same
  files, so nothing the UI does is UI-only. The one command the shell runs without logging
  it is the control channel's `ui.state` reading the job (`job.get`, which changes nothing;
  control-protocol.md). The start screen's actions run in sessions of their own, one fresh
  shell each, because each opens a job and the screen shows only while none is open (M2b.5).

**Built: files (M2b.5).** `pathcraft_ui_egui::files` gives the shell native dialogs,
drag-and-drop, recent files and a start screen. The shell only picks paths with them; opening,
saving, importing and exporting stay the commands above, logged in the Commands tab, and the
typed absolute paths stay beside the dialogs. What the desktop provides comes in through two
traits: a `FileDialog` (open and save; the answer is a path, a cancel, which does nothing, or a
failure, which is shown) and `Settings` (a small store by name, and whether a file is there).
Without them the dialog buttons are disabled with the reason and no recent files are kept.
Each file action is an action of the Messages tab: opening and saving of the job-file scope, an
import (a new job for the part included) of the import scope, a drop of a scope of its own, so
the messages of one drop stay together and the next drop replaces them. The shell's codes for
files (`no_file_dialog`, `file_dialog_failed`, `unknown_file_type`, `wrong_file_type`,
`job_file_extension`, `no_machine`, `recent_not_saved`, `drop_left_out`,
`dropped_path_unusable`; the panel layout's `layout_not_saved`, M2b.9) are explained in `messages::UI_EXPLANATIONS`.

* *Dialogs*: **Open…** (job files, `.json`; `job.open`), **Save as…** (`job.save`; a name
  without an extension gets `.pcjob.json`, another extension than `.json` is refused),
  **Import part…** (STL, 3MF, STEP `.step`/`.stp`, DXF and SVG, all together and one filter per
  format; `part.import`, then `job.edit` with the format `part.import` reports), **Export
  G-code…** (`.nc`, `.gcode`, `.ngc`, `.tap`; a bare name gets `.nc`; then *Export G-code*'s
  `job.run`). Extensions count in any case; on Linux, whose portal matches the filters' globs
  with case, the app's filters list each extension in lower and upper case. A dialog starts in
  the open job's directory or that of the newest recent file of its kind, and a save dialog suggests the job's
  name. A file of the wrong kind (a part picked to open, a job picked to import, any other
  extension) is an error that says what to do, and runs nothing; so is a relative path.
* *Drag-and-drop*: files dropped onto the window are sorted by extension. A job file opens
  (`job.open`, after the unsaved edits prompt of M2b.14; at most one per drop, a second is
  said); then each part is imported into the open job, or, with none open, into a new job for
  the machine chosen in the Job tab, named after the file, once the file was read
  (`part.import`, `job.new`, `job.edit`). Parts dropped with a job that did not open are not imported into whatever job
  is open. Every file not used is listed with why (unknown type, a second job, a path that is
  not absolute or not text), and the messages of every command stay, in order. While files are
  dragged over the window a hint says what a drop does. winit 0.30 delivers drops on X11,
  Windows and macOS, not from its Wayland backend (roadmap, "Open").
* *Recent files*: every job opened or saved and every part imported, by any route, newest
  first, each path once, at most 10, stored after each change as `recent.json`
  (`{"schema": "pathcraft.recent/1", "files": [{"path", "kind": "job" | "part"}]}`, the app's own
  file, not a job format). A list that is not one (not JSON, another schema, larger than 64 KiB)
  starts empty, entries that are not absolute paths of a known kind, repeats and those past 10
  are left out, each with a start-up notice in the Messages tab, never a panic. A file that is gone is shown
  as missing and cannot be clicked; a store that cannot be written is a warning of the
  action (`recent_not_saved`), which is done anyway. The start screen and the Job tab's *Open recent* menu list them;
  a recent part goes into the open job or a new one, as a drop does.
* *Start screen*: in the 3D view's place while no job is open: **Start a new job** (`job.new`
  with the Job tab's machine and name), **Open a job…**, **Import a part…** (a new job named
  after the part), the recent files with *Clear recent files*, and the examples: every
  directory of `$PATHCRAFT_EXAMPLES`, else of `./corpus`, that holds a `job.json` (at most 64,
  their notes as tooltips; the corpus's parts are generated in code, D50); without any it says
  where it looked.
* *The app* (`apps/pathcraft`): `dialog.rs` implements `FileDialog` with rfd. On Linux rfd uses
  only the XDG desktop portal (feature `xdg-portal`, without `wayland`): it asks the portal over
  D-Bus through libdbus, which it loads at run time like libwayland, and falls back to the
  `zenity` program; on Windows and macOS it shows the system's dialog. rfd's GTK3 backend was not
  chosen: GTK is LGPL and links a C library at build time, which the app's Linux build needs
  nowhere else (§13). rfd reports failures only to the `log` crate and returns the same `None`
  as for a cancel, so the app installs a logger that keeps rfd's warnings and errors while a
  dialog is open, and a dialog that ends with errors after its last fallback is a failure the
  shell shows (rule 2), not a cancel; a panic inside the dialog is caught and shown the same
  way. The dialog is modal and the UI thread waits for it. `settings.rs` implements `Settings`
  in `$PATHCRAFT_CONFIG_DIR`, else `pathcraft` in the platform's configuration directory
  (`$XDG_CONFIG_HOME` or `~/.config`, `~/Library/Application Support`, `%APPDATA%`; a relative
  value is ignored), read and written through `DesktopHost` (absolute paths, atomic writes) and
  made on the first write; without a directory the recent files are not kept and a notice
  says so.
* *Tests*: the real dialog needs a desktop session and cannot run headless; the harness's
  `FakeDialog` answers from a queue and records each request, `MemSettings` keeps the store in
  memory, and `Script::drop_files` drops files as egui-winit does. `file_tests.rs` covers open,
  save as, export, cancel and failure, the wrong file types, drops of each type with and without
  a job, the recent list (add, move, trim, corrupt, missing, a failing store) and the start
  screen; the app's tests cover the store on disk, the configuration directory, the examples,
  and telling a failed rfd dialog from a cancel by its log.

**Built: selection in the 3D view (M2b.6).** Hovering over the view highlights what is under
the pointer, a part, a contour of a drawing or a toolpath segment, with a label beside the
pointer (*Contour 1 of plate*, *Segment 194 · Cut · pocket · G-code line 37*); a click selects
it. Picking is geometry in the view and runs no command; the selection (`ViewSelection`) is
view state, never sent anywhere:

* *How it picks* (`view3d::pick`). The view is orthographic, so the ray through a pixel runs
  along the view direction (`Camera::ray`, the inverse of `project`; nothing assumes −Z, rule
  7). Parts: the nearest hit of that ray through each solid's BVH (`Bvh::ray_hit`, §3), the
  BVH built from the scene's mesh on the first pick. Drawing chords and toolpath segments:
  the distance from the pointer on the view plane, within 6 pixels. A line within the radius
  beats a surface, a surface hides a line behind it, and lines within half a pixel of each
  other are a tie that goes to the one nearer the eye (then drawings before the toolpath, then
  the lower index), so the same pointer always picks the same thing. Only what is drawn is
  picked: solids while *Part* is on, the toolpath classes the legend shows, during playback
  the path run so far instead of the preview. The lines are kept in runs of 256 with their
  bounding boxes, and a pick looks only at runs whose box comes near the pointer: with a
  million segments a pick takes 0.6 ms in a debug build, so hovering recomputes it whenever
  the pointer, the camera or what is drawn changes. A contour is a curve of the drawing as
  `geometry.select.curves` counts them, from `view.scene`'s `curve_lines`; a segment knows its
  operation (the preview's blocks) and, once `job.run` posted the program, its G-code line
  (`toolpath.gcode`, §9).
* *Clicks.* A plain click selects what it hit and nothing else; Ctrl- or Shift-click adds a
  contour of the same drawing or removes it (another drawing starts a new set); a click on
  empty space clears the selection. The shell shows a click (`crate::selection`): a part
  selects it in the inspector; a contour selects its drawing, unless an operation is being
  edited, which stays so the contour can be used for it; a segment selects its operation and
  makes its line the G-code tab's current line, opening that tab. Each selects its node in the
  job tree (M2b.17), which marks the picked contours under their drawing and the
  picked segment under its operation. During playback a picked segment moves the playback to
  its step (paused), and the G-code tab follows it as it follows playback.
* *Inspector.* Above the editor, *Picked in the 3D view* lists the selection. With contours
  picked and an operation selected, **Use picked contours** sends one `op.update` with the
  operation's `geometry.part` (the drawing) and `geometry.select: { "curves": [...] }` (a JSON
  Merge Patch from `merge_diff`, so a `regions` selection is replaced, not merged; one undo
  step); it is in the table of actions, and the M2.8 script picks a contour and uses it.
  Without an operation selected it says to select one; when the operation already cuts those
  curves nothing is sent. *Clear picks* empties the selection and runs nothing.
* *Lifetime.* A reloaded scene (after an edit) keeps the picked part and contours while it
  still has them; a picked segment goes, since the program may have changed, and a segment
  picked on the playback path goes with the playback.

**Built: the layout's guard rails (M2b.8).** No state of the job and no text can take the
3D view's room (review C28: on a large STEP part, the export reason wrapped one letter per
line and the status bar covered the window):

* *Status bar*: one line, `theme::size::STATUS_BAR` high, in seven fixed slots
  (`status_bar::slots`): the export state first, the one item that must always be readable
  (28 % of the bar, at least 340 points or half of a narrower bar), then the machine, dialect,
  axes, units, stock and part in fixed proportions of the rest; below 1100 points of window
  width these show their values without their names ("grbl-1.1"). A slot's width depends on
  the bar's width alone, never on its text, so nothing moves when a text changes; a text
  longer than its slot is cut with an ellipsis, the whole item in its tooltip and its
  accessibility label (`theme::status_fit`).
* *Ribbon*: `theme::size::RIBBON_PANEL` high on every tab and in every state: the row of tabs
  with the strip, and one row of groups that never wraps. Below 1100 points of window width,
  and on a tab whose groups with their texts were found wider than the window (their width is
  remembered from the last frame that drew them so; the Job tab needs about 1240 points), every
  button with an icon shows the icon alone (`theme::ribbon_compact`), its name the first line
  of its tooltip and still its accessibility label; the ribbon's fields are three fifths as
  wide, the machine for a new job loses the name beside it (its tooltip), and the hint lines
  are left out (each button's tooltip says what it does). So every group of every tab fits
  beside the others from the least window the app allows (800 × 600) up; were a row still too
  wide (larger fonts), it scrolls sideways, never growing. A line of
  text in a group (the export's state and its last result, a setup's verification) is cut at
  300 points (180 below 1100), the whole text in its tooltip; the strip's job status is cut to
  the room the tabs leave. A text with an icon (`theme::icon_text`) left less than 120 points
  on its row is cut the same way rather than wrapped a letter per line.
* *3D view*: it keeps at least `theme::size::view_min` (two fifths of the window each way, at
  least 320 × 240 points): the bottom panel and the side panels can be dragged no larger than
  leaves it (`PanelSizes`; the side panels share the width in the proportion of their default
  widths, 290 and 330 points, and the bottom panel starts at 200 points or a quarter of a lower
  window). In the view, the rows above the canvas (its buttons, the legend, notes) get what
  `theme::size::canvas_min` leaves, the view's least size less 16 × 80 points, and scroll
  beyond it, so the canvas keeps that size; the playback bar lies over the canvas's bottom
  (M2b.22).
* *Tests* (`layout_tests`): at 800 × 600, 1280 × 800 and 1920 × 1080, the state of review
  C28 (an 800 × 450 × 30 mm STEP box generated in code, a setup whose stock is its box grown by
  2 mm, no operations; `harness::build_part_setup`) and the walkthrough of the corpus 07 pocket
  (built through the UI with a long job name, calculated, every ribbon tab, an export, playback,
  the bottom panel's tabs, the tool library) are scripted, and after every step
  (`Script::checked`) the 3D view and its canvas have at least their least size and the ribbon
  and the status bar their fixed heights. The C28 test failed before: the status bar grew to
  103 points and the canvas fell to 632 × 218 at 1280 × 800. At 800 × 600 the view went from
  168 × 177 points to at least 320 × 287 and the canvas to at least 304 × 160; at 1280 × 800
  the canvas is at least 632 × 270, at 1920 × 1080 at least 1272 × 573. `ribbon_tests` check the ribbon's height, its groups in one row
  inside the window and its buttons' texts or icons on every tab, with and without a job, at
  800, 1099, 1100 and 1920 points, and that the export's result and the job status are cut,
  not wrapped; `status_bar` tests the slots. The app's least window size is 800 × 600, the size these tests
  start from.

**Built: collapsible panels (M2b.9, UX-2, D55).** `pathcraft_ui_egui::panels`; the 3D view
takes the room a collapsed panel frees (review L1: about 21 % of a 1280 × 800 window with every
panel open, 73 % with all three collapsed):

* *Bottom panel*: it collapses to its row of tabs (38 points high; no tab is marked as shown)
  with the button at the right end of that row, *Collapse bottom panel*, or Ctrl+J. It opens
  again on *Expand bottom panel* there, Ctrl+J, a click on any of its tabs (which it then
  shows), and a button that shows one of its tabs (*Show verify report*, the program node's
  *Open the G-code tab* and *Open the Verify tab*, the 3D view's empty states, the toast's
  *Show messages*, a message's button). It opens by itself, while collapsed, on a blocking
  finding of the active setup's calculation (on the Verify tab) and on a new error (on the
  Messages tab, whose list then takes the toast's place over the view); nothing else opens or
  collapses it (D55: no results bar). A pick in the 3D view still selects the G-code tab
  without opening it.
* *Side panels*: the job tree and the inspector carry their heading with a collapse button
  (*Collapse job tree*, *Collapse inspector*; Ctrl+B and Ctrl+I) and collapse to a 28-point
  strip at the window's edge with a chevron, their icon (PathCraft's own, drawn in code) and
  their title running down; the whole strip is the button that opens them again (*Expand job
  tree*, *Expand inspector*; the same keys). A new item's editor (*Add setup*, *Add tool*, an
  operation's Add button) and a message's field or machine open the inspector; *Show parts*
  and *Show tool library* open the job tree. Selecting a node leaves a collapsed inspector
  collapsed. The buttons and strips run no command (`actions::LOCAL`); the keys are in
  `actions::SHORTCUTS` with the others and in the buttons' tooltips.
* *Persistence*: the panels' collapsed states and the sizes the user gave them are kept in the
  settings store (M2b.5) as `ui.json`, `{"schema": "pathcraft.ui/1", "panels": {"tree",
  "inspector", "bottom"}}`, each `{"collapsed", "width"}` or, the bottom panel, `{"collapsed",
  "height"}` (in points, a size only once the user set one). It is written when a panel
  collapses or opens and when the pointer is released after a panel's edge was dragged;
  a window that grows or shrinks changes no stored size. An open panel starts at its stored
  size within the room `PanelSizes` leaves the view (M2b.8), so the guard rails hold in
  every state. A file that cannot be read (not JSON, another schema, larger than 16 KiB,
  `panels` not an object) is a start-up notice and the panels start as by default; a value
  that is not what its key holds (a state that is not true or false, a size outside the
  panel's least size to 8192 points) is a notice and its default, the rest is read; other keys
  are ignored. A store that fails is a warning, `layout_not_saved`, once for each layout.
* *`ui.state`* gives `panels`, the same object as the file (additive, control-protocol.md).
* *Tests* (`panels::tests`): each panel collapsed and opened by its button, its strip, a tab
  and its key (also in a text field), with the regions' sizes; the bottom panel opened by a new
  error (on Messages, the toast dismissed) and by a blocking finding (on Verify), and left
  collapsed by a calculation that passes, by edits and by an error already seen; the *Show*
  buttons opening their panels; the layout written, read at the next start and applied (a
  collapsed state, a remembered width, stored sizes); a dragged width stored on release and a
  narrower window storing nothing; malformed files and values; a failing store; the view's
  share of 1280 × 800 with every panel collapsed (at least the review's 55 %). `layout_tests`
  script the panels collapsing and opening over the calculated pocket job (through the ribbon's
  tabs and a playback) and the state of review C28 with every panel collapsed, at 800 × 600,
  1280 × 800 and 1920 × 1080, and check a collapsed panel's size besides the guard rails.

**Built: the basics (M2b.14, UX-7).** `pathcraft_ui_egui::shortcuts` and `basics`; each key and
each answer of the prompt runs the code its button runs, so the same commands, and is listed
in `actions` (`SHORTCUTS`; *Save changes* and *Don't save* in `ACTIONS`, *Cancel* in `LOCAL`):

* *Keyboard shortcuts*: Ctrl+N New job, Ctrl+O Open…, Ctrl+S Save (Save as… for a job without
  a file), Ctrl+Shift+S Save as…, Ctrl+Z Undo, Ctrl+Y and Ctrl+Shift+Z Redo (⌘ for Ctrl on a
  Mac); Delete removes the node selected in the job tree (M2b.17): an operation, a part, a
  tool of the job or a setup (Remove operation, Remove part, Remove tool, Remove setup), and
  nothing on any other node; Enter in a field of an
  editor applies that editor (the operation, part, setup and tool editors and the new ones);
  F fits the 3D view, 1–4 are its Top, Front, Right and Iso views; Space plays and pauses an
  open playback, or opens one (Simulate), and Left and Right step it back and on (Back,
  Forward; M2b.22). A key fires only where it cannot mean something
  else (`actions::When`): while a text field has focus only the Ctrl+N/O/S/Shift+S keys (no
  field uses them) and Enter; Ctrl+Z and Ctrl+Y are the field's own undo there; the plain keys
  fire only while no widget has keyboard focus, so a focused button keeps Space and Enter,
  Delete also while a row of the job tree has it (M2b.24, below). No key fires while the
  prompt is open. A key does what its button would, where the button
  could (Ctrl+Z with nothing to undo does nothing). Each button's tooltip names its keys
  ("Shortcut: Ctrl+S"), the ribbon's, the editors' apply buttons, *Remove part*, the 3D view's
  Fit and views and the playback's Play, Pause, Back and Forward.
* *The unsaved edits prompt* replaces the "Discard unsaved edits" checkbox (review R1). When
  New job, Open (typed, Open…, Open recent, an example, a dropped job file) or the window's
  close button would replace a job with unsaved edits (`job.get`'s `modified`), a modal asks
  *Save changes* / *Don't save* / *Cancel*, and what was asked for waits. *Save changes* runs
  `job.save` (Save as…'s dialog for a job without a file) and, once the job is saved, goes on;
  a failed save or a cancelled dialog stops there. *Don't save* goes on with `discard: true`,
  the same command the CLI and MCP send. *Cancel*, Escape or a click beside the prompt does
  nothing. A drop that opens a job waits whole, its parts with it. Closing: the shell cancels
  eframe's close request (`ViewportCommand::CancelClose`) and asks; an answer that goes on
  closes the window (`ViewportCommand::Close`), and that close is not asked about again. An
  unsaved new job counts as unsaved edits, as the engine counts it.
* *Undo and redo name their step* (review M6): a note over the top of the 3D view for four
  seconds, "Undid: move face" or "Redid: add pocket", from the summary the edit was recorded
  with (`job.get`'s `undo` and `redo`, read before the step; `job.undo` also reports it as a
  note in the Messages tab). The Undo and Redo tooltips name the next step ("Next: move face").
* *The window title* (review W6): the job's file name, its name too when it differs from the
  file's ("07-pocket-rect (job.json)"), "(not saved yet)" for a job without a file, and a mark
  for unsaved edits: "plate.pcjob.json • — PathCraft"; "PathCraft" with no job. It is sent with
  `ViewportCommand::Title` when it changes.
* *Tests* (`basics_tests`, and the app's `closing_with_unsaved_edits_asks_first`): every
  shortcut through the harness's key events against its button's commands and params, the
  keys that must not fire while typing (and Enter, which applies, only in an editor), the
  prompt on every path (New job and Ctrl+N, Open, Open…, Ctrl+O, Open recent, a drop, the
  close request) with each answer, Save changes for a job without a file, the undo and redo
  note and tooltips, and the title and its viewport command. The snapshot example shows the
  prompt (`unsaved-prompt`) and an undo's note (`undone`).

**Built: what exists, and what to do next (M2b.10).** The 3D view draws what the job has as
soon as it has it: an imported part without a setup, in the job frame (`view.scene` returns
the parts of a job without a setup), and a setup's stock with its coordinate origin before
any operation, in the setup's workpiece frame (`view.scene` resolves both without an
operation, §9). The shell runs `view.scene` whenever a job is open; a job with neither part
nor setup has an empty canvas (`ViewState::Empty`). The origin is drawn at the workpiece
frame's zero: a dot with the setup's WCS register (`G54`) and X, Y and Z arrows (red, green,
blue) of a fixed length on screen along the frame's own axes, so nothing assumes the tool axis
(rule 7); an axis seen end-on has no arrow (`View3d::origin_axes`). The status bar's part and
stock come from the same scene, so the stock is there as soon as the setup has one, and a
part without a setup is there in the job frame.

While the canvas has no toolpath to show, an empty state on it (`empty_state`) says what to do
next, with the button for it, in place of the lines above the canvas (`job_frame`,
`no_toolpath`, the red `no_setup`, "No toolpath"). On an empty canvas it is a card a third
of the way down; over a scene it is a strip along the canvas's bottom edge, so the part,
stock and origin stay in view; a canvas smaller than 160 × 100 points has none. In order:

* no part: *Import the part…*, the Geometry tab's *Import part…* (the file dialog,
  `part.import`, `job.edit`);
* no setup: *Add a setup*, the Job tab's *Add setup* (the new setup's editor);
* no operation: *Choose an operation* (the Toolpaths tab);
* not calculated, or changed since: *Calculate this setup*, the Toolpaths tab's *Calculate
  setup* (`job.run`, and `sim.render_png` and `sim.stock` after `verification_failed`);
* a calculation of the job as it is now that failed verification: *Show the findings* (the
  Verify tab);
* one that failed otherwise: *Show the error* (the Messages tab).

Each button runs the same code as its ribbon counterpart and is in the table of actions
(`actions.rs`). There is no empty state while a playback, or a toolpath of the job as it is,
is shown; over a toolpath that is out of date, or a program that failed verification, the
strip says so (M2b.13, above). The view
still lists the scene's other diagnostics above the canvas (a part's import warnings, for
example).

Tests (`empty_state_tests`):

* a new job asks for the part. Importing it through the empty state runs what the ribbon
  runs, and the part shows in the job frame with the status bar's part. The view then asks
  for a setup, with no `no_setup` and no info line;
* a setup without operations shows its 80 × 60 × 15 mm stock in the workpiece frame. Its
  origin is on the stock's corner: X right and Y up from the top, Z up from the front. The
  view asks for an operation;
* an uncalculated pocket asks for a calculation. One that fails verification points to the
  findings, an undo asks again, and a passing calculation ends the empty state;
* the view's notes leave out exactly what the empty states say.

The scripted action test clicks every empty-state button. The snapshot example has the
screens `new-job`, `part-no-setup` and `setup-no-ops`.

**Built: choices in words (M2b.15).** The editors and lists show the job format's values in
words; the values written, the commands and their log stay the format's.
`pathcraft_ui_egui::labels` holds one label table per enum the UI shows (the operation kinds,
as the ribbon names them: `dropcutter` is "Raster finishing", `zlevel` "Z-level roughing"; the
coordinate origin and a corner's sides; the work offsets; the patterns; climb and conventional;
a profile's side; the drill cycles with their G-code cycle, "Peck (G83)"; entry, leads and
retract; the geometry selection; materials; stock shapes, workholding and clearance; cutters;
units; part formats; the tool axis's kinds). Each table names the schema's `$defs` entry it
covers, and a test per enum walks that entry's variants in the job schema generated from the
job crate and fails on a variant without words or words for a value the format lacks, so a
variant added later never shows raw; a value no table knows (from a newer file) is shown as it
is. A form field takes a table (`Field::labels`): its choice shows the words, its option
list and the combo's accessibility value too, so tests choose by the words; a test checks that
every choice of every editor has a table naming each of its values, the job's own ids (tools,
parts) excepted.

* *Origin corner picker* (`corner_picker`): the coordinate origin is picked on a small drawing
  of the stock box (oblique, from the front, the right and above, the axes labelled), its eight
  corners and the middle of its top clickable, in place of the three min/max and top/bottom
  choices of `stock_corner`, while the origin is not chosen yet, a stock corner or the stock top
  centre. A corner writes `stock_corner` with its `x`, `y` and `z`, the middle of the top
  `stock_top_center`, the values the choices wrote; the chosen spot is marked and named under
  the drawing ("Top front left corner"). Every spot is a radio button with its own
  accessibility label ("Origin: top front left corner"), which the scripted pocket job clicks.
  A point on a part or in the job frame keeps its fields. The format has no bottom centre, so
  the picker offers none.
* *Tool axis*: the operation editor says "Tool axis: Vertical (+Z)" for the fixed axis
  `[0, 0, 1]`, "Pointing down (−Z)" and "Horizontal (+X)" along the other axes, "Tilted along
  (x, y, z)" otherwise, and names an indexed, wrapped or simultaneous axis with its joints; the
  value itself is on hovering it. It is display only and reads the operation's own value
  (rule 7).
* *Contours from 1*: the 3D view's pick label ("Contour 1 of plate"), the inspector's and the
  job tree's picks ("Contours 1, 4"), and the selection's Contours and Regions fields number
  from 1, as people count; the job still counts from 0 (`Kind::IntList { first: 1 }` adds and
  subtracts one, and 0 is an error beside the field).
* *Names*: the inspector's heading names an operation as its id and its kind in words
  ("finish · Raster finishing"), the job tree's row the kind only where the id does not say it
  (M2b.17); a part's row shows its format in words ("plate", "DXF drawing · mm") with its
  file's name and path on hovering it, and the part
  editor its format and file name ("DXF drawing · plate.dxf"), the whole path in the tooltip.

Tests: `labels::tests` (one per enum against the schema, the tool axis in words, contours from
1), `corner_picker::tests`, `editors::tests::every_choice_of_every_editor_shows_words`, and
`words_tests` (the picker writes the format's values on an existing and a new setup, choices
show words and send the format's values, contours are written from 0, the part's file name).
The pocket script picks its origin on the drawing and stays byte-identical to the CLI.

**Built: placement (M2b.16, UX-9, D59).** `pathcraft_ui_egui::placement` places a part on the
stock and says when it or the stock does not fit, from what the shell already has: the 3D
view's scene of the selected setup (each part's box and the stock box in the workpiece frame,
and `wcs_origin`, the frame's zero in the job frame), the open job and `machine.list` (each
linear axis with its direction and travel, §9). No command runs for a notice.

* *Presets*: the part's inspector shows "Place on the stock of <setup>" above its editor:
  *Centre on the stock top* (in the accent), *Centre on the stock* (X and Y; the height
  stays), *Top on the stock top*, *Bottom on the stock bottom* (X and Y stay), the four corners
  in X and Y as they lie seen from above (*Back left corner* … *Front right corner*; left is
  X min and front Y min, as the origin corner picker says; the height stays) and *Part zero on
  the origin* (the file's 0, 0, 0 on the setup's coordinate origin). Each is one `job.edit` of
  `/parts/<i>/transform` (one undo step, "place part plate: centre on the stock top of setup
  top"); one that changes nothing sends nothing and says so. The move is worked out in the
  workpiece frame, whose +Z side of the stock is its top, and goes back to the job frame
  through the setup's orientation (a move `d` there is `Rᵀ d` in the job frame, rule 7); the
  part's rotation, scale and mirror stay, and only the coordinates that move change, rounded to
  0.0001 mm (the scene's points are `f32`; a drawing's arcs come as chords within 0.01 mm). A
  drawing is flat: its top and bottom are its plane, and its depth comes from its operations,
  which the group's hint says. With several setups the presets use the selected one's stock,
  and the hint says the part moves for every setup. They are disabled, with the reason in the
  group and in their tooltips, without a setup, while the view has no scene of the setup, when
  the stock is made from this part (it moves with it), and while the part's editor holds
  values not applied (a preset would replace them). The review's case (W2): corpus 07's
  drawing lands on the stock's bottom corner; *Centre on the stock top* puts it at
  (10, 10, 15), the corpus job's transform.
* *Notices* (D59): a used part of the selected setup (its operations' parts, the part its stock
  is made from and the one it is verified against; every part while it names none) lying
  more than 0.001 mm outside the stock, `part_outside_stock` ("Part plate sticks out of the
  stock of setup top: 30 mm past its right side (X max)"), and a stock longer along a linear
  machine axis than the axis travels, `stock_over_travel` (the box projected on the axis's
  direction, the workpiece frame's axes taken as the machine's at all rotary joints 0; a
  machine with a rotary axis gets no travel notice until M6). They are warnings of the
  Messages tab's scope *placement notice* (`Messages::set_notices`), worked out again whenever
  the view loads: a notice stays while its condition does and moves to *Earlier* when it goes,
  never shows a toast, and its button shows the part's move or the setup's stock (a pointer
  into the job). In the 3D view each outlines its box in the warning colour with a short label
  (`ViewNotice`). The job stays valid, and the oracle still judges what the program does.
* *Triad*: the canvas's top left corner shows the frame's X, Y and Z (red, green, blue) as the
  camera sees them, foreshortened, an axis seen end-on without an arrow, in the job frame too
  (`View3d::corner_triad`; review finding V5); the coordinate origin at the frame's zero is
  M2b.10's. Showing the origin while the corner picker is hovered was left out: the picker is
  a form field, and the stock it would show is the one being edited.

Tests (`placement::tests`): every preset's move on a box, back through a turned workpiece
frame, the rotation kept, rounding and non-finite values; on corpus 07's drawing every preset
as one `job.edit` and one undo step (undone and redone), nothing sent when it changes nothing,
and *Centre on the stock top* giving the corpus job's transform; on the corpus 01 block turned
90° about Z the box centred on the stock top and its rotation kept, and the presets waiting
while the editor holds values; two setups (the selected one's stock) and the reasons; the
notices' wording, the travel of a rotary or incomplete machine, and in the shell both notices
appearing, outlined, not toasting, located and going with their condition (an edit, an undo,
the setup removed); the triad seen from the top and the front. The presets are in
`every_ui_action_maps_to_a_registry_id`, and the snapshot example has the screens `placement`,
`placed`, `part-outside` and `stock-over-travel`.

**Built: the job tree, step 1 (M2b.17, UX-10, D56).** The left panel is one tree
(`pathcraft_ui_egui::job_tree`) in the order work is done in the shop: **Machine**; **Tools**,
the job's tools and under them the user's **Tool library** (M2b.25) with its tools, folded at
first; **Parts**; then each **setup** with its **Stock**, **Origin**, **Workholding** and
**Clearance**, its operations in run order, and its **Program**. It replaces the Setup and
Geometry & operations tabs, the tool library window and the strip's setup selector:

* *Rows.* Each row is one line: a fold chevron where the node has rows under it, the node's
  icon (PathCraft's own, drawn in code: machine, tool, library, part, setup, stock, origin,
  workholding, clearance, each operation kind, program; `icons.rs`), its name and one key
  value in the hint colour ("pocket · to -4 mm · T1", "Aluminium · box 80 × 60 × 15 mm",
  "top front left corner · G54"; finding E9: no repeated id and kind), and for an operation
  and a program its status at the right end (an operation: verified, out of date, failed with
  its code, disabled; a program: not calculated, without operations, out of date, or the
  calculation's verdict in the Verify tab's words, `findings::Verdict` of M2b.12: passed,
  passed with N warnings in the warning colour, D57, failed with N blocking findings). Texts are cut to the panel's width with the whole text on hovering,
  never wrapped. The active setup's row carries an accent bar. The rows are built as data
  first (`Shell::tree_rows`, one flat list) and drawn after, so the tree is tested without
  drawing it and a row can be walked to with the keyboard (M2b.24); M2b.18's placeholder rows
  are further rows of that list.
* *Labels.* Each row's accessibility label names its node, which tests and agents click:
  "Machine of the job", "Tools of the job", "Tool flat6", "Tool library", "Library tool
  flat6.35", "Parts of the job", "Part plate", "Setup top", "Stock of top", "Origin of top",
  "Workholding of top", "Clearance of top", "Operation pocket", "Program of top"; its value is
  the row's text with its status ("pocket, to -4 mm · T1, out of date"), and a selected
  row is toggled on. A fold button is "Fold Tool library" or "Unfold Setup top". An item being
  added shows as a row while its editor is open ("New tool", "New setup", "New operation",
  under the active setup). The inspector's heading of a node is labelled "Inspector: …", apart
  from its row.
* *Selection.* A row only selects its node (`Selection`; it runs no command, `actions::LOCAL`
  says so through `job_tree::is_tree_label`). A setup's node, one of its four items, its
  program or one of its operations makes that setup the active one: the tree is the setup
  selector (D56), and the 3D view, the bottom panel, the export and new operations follow it.
  Folding changes nothing else; the library starts folded, the rest unfolded. A node
  selected from elsewhere (*Locate*, a pick, a ribbon button) is scrolled into view.
* *The inspector edits every node* with the editors that were in the tabs and the window: the
  machine (its choice, *Machine*, one `job.edit` of `/machine`, its axes and dialect), the tools
  and parts as groups (what they hold, where one is added), a job tool (*Save to library*,
  *Save as preset for <material>*, its editor, *Remove tool*), a new tool (*Add the tool*,
  *Cancel new tool*), the library and a library tool (*Add to job*, *Remove from library*), a
  part (M2b.16's placement presets above its editor, on the stock of the setup the tree made
  active), a setup and a new setup, an operation and a new one, and a program: its state, its
  files with their lines, whether it can be exported and why not, the last export, and *Open
  the G-code tab* and *Open the Verify tab*. A setup's stock, origin, workholding and
  clearance nodes show the setup's editor scrolled to that field (`Form::reveal`), opening
  its Advanced section for workholding and clearance, without marking or focusing it.
* *Ribbon.* The Job tab's Tools group has *Add tool* (the new tool's editor) and *Show tool
  library* (the library's node, unfolded); *Add setup* selects the new setup's node, *Show
  parts* the parts' node, and the Toolpaths tab's Add buttons the new operation's. The strip
  holds Calculate all and the job status.
* *What points somewhere selects a node*: *Locate* and a message's button (a field of an
  operation, setup, part or tool; `/machine` the machine's node; a calculation's findings the
  setup's program), the Verify tab's *Locate* (the finding's operation), and a pick in the 3D
  view (a part, the drawing of a contour, a segment's operation), whose picks the tree marks
  under the part's or the operation's row. Delete (M2b.14) removes the selected operation,
  part, tool of the job or setup; on any other node it removes nothing.
* *`ui.state`* says `"left_tab": "Job tree"` and gives `selected_node`, the selected row's
  label (additive, control-protocol.md).
* *Tests* (`job_tree::tests`): the pocket job's rows in shop order with their texts, depths and
  labels, each in the accessibility tree; statuses after a calculation, an edit and a failed
  verification; every node selected by its label with its editor in the inspector and no
  command run; a setup item revealing its field; any of a setup's nodes making it active and
  a new operation going there; the rows of new items; folding; a removed node leaving the
  tree; rows one line high inside the panel at 800 × 600 with a long name, and a node
  selected from elsewhere scrolled into view there (it was not before); the texts of
  every stock shape, origin, workholding and clearance. The harness's helpers
  (`build_pocket_job`, `build_part_setup`, `fill_new_setup`) and every UI test go through the
  tree; the byte-identical pocket script and `every_ui_action_maps_to_a_registry_id` (which
  now clicks every kind of node, the fold buttons and the program's buttons) pass. Snapshot
  screens `machine` and `program`.

**Built: the job tree, step 2 (M2b.18, UX-11, D56).** What the job still needs shows in
the tree, in the place it will be, and replaces the rejected step strip of M2b.7: no bar is
added, and the tree already on screen carries it (`Shell::todos`, `job_tree::Todo`).

* *Placeholders*, in the order of the work (the owner on #140): **Choose the machine** under
  Machine while the job's machine is not in the machine library (and not inline; the Machine
  row then reads "not in the library"); **Import a part** under Parts while it has none,
  unless every operation is a facing, which needs none; **Add a setup** while it has none;
  **Add an operation** under a setup without one (**Switch on an operation** when all of its
  are switched off), before its program; and **Calculate** under a setup's program while it is
  not calculated ("generate, post and verify") or out of date ("the job changed since"). A
  tool is no step: a job without tools lacks nothing, because an operation's Tool choice
  offers the tool library's tools beside the job's (below). The job format requires a setup's
  stock, material and coordinate origin, so no job lacks them and no placeholder stands for
  them. Each row is quieter than a node (its icon in the hint colour), with what it takes in
  the hint colour ("Import a part, STL, 3MF, STEP, DXF or SVG"). A placeholder never blocks: a
  setup can be added before a part, a tool by hand with *Add tool* at any time, and every
  ribbon button stays where it is.
* *The next step*: the first placeholder reads "Next: import a part" in the accent, its row
  outlined. Where a fold hides it (a setup), the folded node's row carries the mark and the
  hint; while the new setup's or operation's editor is open, that new item's row stands in
  the placeholder's place and carries it. So exactly one row is the next step while anything
  is missing, and none once the job is calculated as it is. A folded setup's
  row shows its program's status.
* *A placeholder only navigates* (`Selection::Todo`): it is a row of the flat list like any
  node, selected by a click or the keyboard, labelled "To do: import a part", "To do: add an
  operation to top", "To do: calculate top" (`job_tree::TODO`, in `actions::LOCAL_PREFIXES`).
  The inspector shows where its step is done: the machine's choice, the parts with the
  Geometry tab shown, the new setup's editor, the setup's operations with the Toolpaths tab
  shown (its Add buttons open the new operation's editor), the program with the Toolpaths
  tab shown (*Calculate program*, M2b.23). It runs no command; the editor it shows runs the commands it
  always ran. Once its step is done the node in its place is selected (the program after a
  calculation, the machine once it is in the library), and an added item selects itself.
* *Tools from the library in the operation* (`editors::tool_choice`): an operation's Tool
  choice lists the job's tools, then the tools of the user's tool library (M2b.25; the demo
  tools of a fresh installation among them), each read "flat6.35 (from your tool library,
  demo)". A library tool the job holds as it is (id, cutter and presets) is offered once, as
  the job's. Applying the operation (*Add the operation*, *Apply operation*) with a library
  tool sends one `job.edit` in place of `op.add` or `op.update` (the action table's
  `with_library_tool`) that copies the tool into the job as *Add to job* does
  (`tool_library::entry_for_job`) and adds or changes the operation, so one Undo takes back
  both ("add pocket, with tool flat6.35 from the tool library"); the validator checks the job
  with the copy in it, on leaving a field and on applying. Where the job uses the library
  tool's id for another tool, the copy takes a free one and a free T number, never the job
  tool's place, and the choice says so before the apply ("added as flat6.35-2"). A new
  operation in a job without tools starts with no tool chosen: a library tool is the user's
  choice, never taken for granted. "No tool to choose" shows only when the job and the
  library both have none, pointing to *Add tool* and *Save to library*.
* *Failures on their operation*: a failed calculation marks the operations whose lines hold
  a listed blocking finding, or that the error points at, from M2b.12's grouping by
  operation (the lines each operation wrote, `ops`): "failed: gouge into the part (20)", or
  "failed: 2 kinds of blocking finding (25)". The setup's other operations read "not
  verified" in the hint colour (`OpStatus::NotVerified`): they are not the failure, but
  nothing of the program is verified; their inspector says why. The program carries the
  verdict, and the strip counts them apart ("1 of 2 operations failed, 1 not verified"). A
  failure that names no operation (findings of the whole program, findings only counted, an
  error without a place) stays on every operation, as before.
* *Tests* (`job_tree::todo_tests`): the placeholders of no job, a new job without tools (the
  part first, no tool asked for), then with its tool, its part, its setup, its operation,
  calculated and edited again, each in its place with exactly one next; a job without tools
  whose next step is the calculation once it has a part, a setup and an operation with a
  library tool; the machine missing from the library; the next mark on a folded node and on
  the new setup's and new operation's rows; every placeholder selecting where its step is
  done (inspector and ribbon tab), running no command and being the one selected row; a
  profile that cuts into a block the pocket stays clear of, failed on the profile and not
  verified on the pocket, with the strip's count; a failure of the whole program staying on
  every operation.
  `every_ui_action_maps_to_a_registry_id` clicks every kind of placeholder (a session of its
  own on a new job) and adds and changes a facing with a library tool, and the pocket script
  stays byte-identical. The Tool choice (`editors::tool_choice::tests`,
  `tool_library::tests`): the job's tools then the library's,
  labelled, a clash naming the copy's id; a new operation with a library tool taking its
  preset and adding tool and operation in one undo step that one Undo removes; an operation
  changed to a library tool whose id the job uses copied under a free id, the job's tool left
  as it was. Snapshot screens `tree-placeholders` (a new job without tools),
  `tree-calculate`, `tree-failed-operation` and `op-library-tool`.

**Built: export feedback (M2b.23, UX-16, D61; review findings M5, X1, M8).**
`pathcraft_ui_egui::export`, with the export state of `status_bar`:

* *The export state* is `Shell::export_block`: locked (no job, no setup, no enabled operation,
  not calculated yet, or a calculation that failed or has a `block` finding), or out of date
  (an operation, or the job the setup depends on, changed since the calculation), or nothing
  (Export writes at once). `export_lock` is the locked reason alone. The status bar, the Export
  tab and the program node say it in the same words: "Export locked: …" or "Export asks to
  recalculate: …".
* *Calculate beside the reason* (X1). Where a calculation clears the reason (not calculated,
  out of date) a small *Calculate* button sits beside it: *Calculate* at the right end of the
  status bar's export slot (the text is cut before it), *Calculate setup* in the Export tab
  (the Toolpaths tab's action; the two tabs are never on screen together), *Calculate program*
  in the program node. Each runs what *Calculate setup* runs (`job.run`, and `sim.render_png`
  with `sim.stock` when verification fails). A failed verification has none: calculating the
  same job again does not change it (D57: blocking findings lock).
* *The prompt* (D61). A program out of date no longer locks export: *Export G-code*, *Export
  G-code…* and the program node's new *Export program…* (the save dialog, then the export)
  open a modal "Program out of date – recalculate?" naming the setup and why. *Recalculate*
  calculates the setup and then, if the oracle passed it, exports it: `job.run` with the typed
  output file, or the save dialog first for the dialog buttons (the dialog opens only after the
  answer). A recalculation that does not pass exports nothing and says why in the Messages tab
  and the Export tab ("Export locked after recalculating: setup top failed with N blocking
  findings; nothing was exported", `export_locked`). *Cancel*, Escape or a click beside it
  exports nothing and runs nothing. Nothing is exported from a stale calculation: the export
  is `job.run` on the job as it is, written only when the oracle passes it, and its sha256 is
  checked against the program shown. No keyboard shortcut exports; none fires while the
  prompt is open.
* *The toast* (M5). An export that wrote its files shows a toast in the 3D canvas's top right
  corner: "Exported setup top: 1 file" (or "N files, one per tool"), each file as "block.T1.nc:
  T1, 169 lines" with its whole path on hovering, the folder ("in /out"), *Show folder* and
  *Dismiss*. It stays 12 seconds, longer while the pointer is on it, and gives way to an
  error's toast while that shows. The Export tab's "Wrote …" line stays.
* *Show folder* is a host action outside the registry, like the file dialog: the front end's
  `files::FileManager` shows the folder, and the button runs no command (`actions::LOCAL`).
  The app's `NativeFolders` starts the platform's own opener (`xdg-open`, `open` on macOS,
  `explorer` on Windows) for an absolute folder that is there, and does not wait for it; no
  dependency is added. Without a file manager the button is disabled with the reason; a
  failure is a `show_folder_failed` message, and the files stay written.
* *A failed import leaves no job behind* (M8): done by M2b.11 (`import_into_job` reads the
  part before it starts the new job; `messages::tests::a_failed_import_leaves_no_new_job`).
* *Tests* (`export_tests`): the toast of a two-tool job naming both files, their tools and
  lines and the folder; *Show folder* asking the fake file manager for `/out` and running no
  command, a failing file manager's message, *Dismiss*, and the button disabled without a file
  manager; *Calculate* beside the not-calculated and out-of-date reasons in all three places,
  each running `job.run`, and none beside a failed verification; *Cancel* running and writing
  nothing, *Recalculate* running `job.run` and then `job.run` with the output and writing the
  newly verified program byte for byte (the program node's through the dialog, asked only
  after the answer); a recalculation that fails verification writing nothing and saying why.
  `every_ui_action_maps_to_a_registry_id` clicks the three *Calculate* buttons, *Export
  program…*, the prompt's *Recalculate* (once failing, once passing) and *Cancel*, *Show
  folder* and *Dismiss*. Snapshot screens `exported` (the toast), `export-locked` and
  `recalculate` (the prompt).

**Built: accessibility (M2b.24, UX-17).** The review's findings K2 and K4, to WCAG 2.2 AA:

* *Contrast.* Every text colour reads at 4.5 : 1 or more on every background it is drawn on
  (`theme::text_pairs`, 105 pairs: the text hierarchy on the app, panel, ribbon, group, field,
  hovered and selected surfaces, the severities as text, on a badge and in a notice's tint,
  a button's text in each state, the hovered tab). The palette moved as little as that
  needed: the accent darker (white on a hovered primary button was 3.7 : 1), the hint grey
  lighter (4.1 : 1 on a group), the error red lighter (4.5 : 1 on a group, 4.0 in its
  notice), and the selection a dark teal at about a group's lightness, so that a selected
  row's value and status read on it (its hint was 2.5 : 1); a selected row of the job tree
  has a teal edge. The focus ring's colour stands at 3 : 1 against every surface and fill
  (`theme::focus_neighbours`). Disabled widgets are left out, as WCAG leaves them.
* *Weight.* egui bundles one proportional face, Ubuntu Light (weight 300), and fonts are
  never committed (rule 8, D45), so there is no Regular face to switch to. The theme draws the
  light face heavier: a glyph's coverage becomes opacity through a gamma of 0.28
  (`theme::TEXT_COVERAGE`) in place of egui's dark-mode curve (about 0.5), which thickens the
  thin strokes at 11 to 13 points. A Regular face in `PATHCRAFT_FONTS_DIR` goes in front of
  the bundled one (M2.1).
* *A visible focus.* `theme::focus_ring`, once per frame after everything else, draws a
  2-point ring in `color::FOCUS` around the widget with keyboard focus, of any kind: buttons,
  fields, tabs, check boxes, Advanced headers, the job tree's rows. It shows while the
  keyboard was used last (a key pressed after the last pointer press), as a browser shows
  `:focus-visible`; a click into a field shows its cursor instead.
* *The job tree by keys.* The tree is one Tab stop: its selected row, or the first while none
  is selected, takes the focus; the other rows and the fold chevrons are not in the Tab order
  (`job_tree::row_id` gives each row a stable id). With a row focused, Up and Down select the
  row before or after, Home and End the first and the last, and the focus moves with the
  selection; Right unfolds a folded row and moves into an unfolded one, Left folds an
  unfolded row and moves out of any other to its parent; Enter shows the node in the
  inspector and moves the focus to the inspector's first field or button, from which Tab goes
  on through the editor and Shift+Tab back to the tree. The tree takes these keys from the
  input, so egui does not also move the focus to the nearest widget with the arrows and the
  field the focus moves to does not see the Enter. They select only and run no command
  (`job_tree::tree_move`).
* *The ribbon by keys.* Tab reaches the ribbon's tabs, the strip, then the selected tab's
  buttons and fields group by group from left to right (a stack from top to bottom), each
  once; Enter or Space presses the focused one, as egui does for every button.
* *The focus rules* (`actions::When`): the arrows, Home, End and Enter are the tree's while
  one of its rows has the focus, and none of them is a shortcut; the plain shortcuts (F, 1–4,
  Space) fire only while no widget has the focus; Delete fires then too and while a row of the
  tree has it (`When::UnfocusedOrTree`: it removes the selected node, which is the focused
  row), and the row that takes its place keeps the focus. Escape leaves the tree (egui drops
  the focus), and the plain keys fire again.
* *Tests* (`theme::tests`, `a11y_tests`): the contrast table at 4.5 : 1, and the review's pairs
  of the old palette failing it (3.45 : 1 for text on the old accent); the focus ring's
  contrast; the heavier coverage; Tab through a field, buttons, an Advanced header and a tab
  of the theme's widgets, each with the ring drawn around it (a painter check of the frame's
  shapes), Space pressing the focused button, the ring gone after a pointer click; the tree's
  keys on the pocket job's rows, and walked by keys in the shell (selection, folding, Home,
  End, the library unfolded, Enter into the inspector, Shift+Tab back) without a command;
  Tab through the ribbon in order with the ring on each, every enabled button reached, Enter
  on a tab and Space on a button; and the focus rules (the arrows without focus, 1 and F not
  firing on the tree, Delete removing the focused operation with the focus kept, the plain
  keys again after Escape). `every_ui_action_maps_to_a_registry_id` and the byte-identical
  pocket script pass. Snapshot screens `keyboard-tree` and `keyboard-ribbon`.

Four rules make verification visible:

* **No export without a passing verification.** The export action shows the verify status and is
  disabled while verification has a `block` finding; a program out of date is recalculated and
  verified before anything is written, or nothing is (D61; the pipeline enforces this anyway,
  §13).
* **Warnings cannot disappear silently.** Unreachable regions and other warnings stay in the
  always-visible verify panel until the job changes. They can be acknowledged, not hidden.
* **Units and context are always visible:** display units, the part's bounding box (§3), and the
  selected machine and dialect, in the status bar. This guards against a wrong unit or machine.
* **Playback shows what the oracle checked.** Simulation playback runs from the oracle's stock
  model, not from the toolpath preview.

---

## 10. Determinism

Requirement: the same job + same PathCraft version gives **byte-identical G-code** on every
Tier 1 platform (§2, "Platforms and toolchain"), wasm included. CI enforces it by comparing the
same goldens on all of them. Shared goldens keep CI exact, and a
user's file can be reproduced bit for bit when they report a problem. Safety does not depend on
it: the oracle verifies every program on the platform that produced it.

| Source of nondeterminism | Rule |
|---|---|
| Hash-map iteration | No `HashMap`/`HashSet` iteration in anything that influences output. Use `BTreeMap`/`IndexMap`. Enforced by a clippy `disallowed-types` list in L1–L5, with an allow-attribute and comment where only lookup is used. |
| Parallelism | `rayon` only as `par_iter().map(pure).collect()` (order-preserving). No parallel float reductions. `xtask golden` runs each case with `RAYON_NUM_THREADS=1` and `=8` and compares bytes. |
| Transcendentals | `sin/cos/atan2/sqrt…`: `sqrt` is IEEE-exact. Everything else goes through the `libm` crate (pure Rust), wrapped in `geom::m`, never `f64::sin`. Platform libm results differ in the last ulp. `disallowed-methods` enforces this. |
| Dependencies | A dependency that influences output (offset kernels, geometry, import) is audited for `std` transcendental calls before it is adopted, and the audit is recorded in `ATTRIBUTION.md`. One that uses them is fixed upstream, forked, or kept out of output-affecting code. The cross-platform golden comparison catches any slip. truck (STEP import, §3) uses them while it converts the file and is used as it is (accepted for v1, D51); none of its float results reaches a STEP part's mesh, which PathCraft computes itself (M3.13). Goldens use parts generated in code. |
| FMA / fast-math | Rust never fuses implicitly. `mul_add` is banned outside `geom::m`. |
| Float formatting | `core::fmt` (exact, platform independent) via `post::fmt_fixed`. |
| Time, randomness, environment | No timestamps, user names, hostnames or paths in output. Optional header metadata comes only from the job. Any RNG is seeded from the job. |
| Inverse kinematics | Solution choice follows the fixed policy in §5.1 (hints, least travel, fixed tie-breaks). No iterative solver whose result depends on start values or thread count. |
| IDs | Op ids and region ids are deterministic (sequential, or derived from the input). No UUIDv4. |
| Inputs | Part files are hashed. Import is deterministic (stable triangle order). |

Golden tests (`tests/golden/<case>/`) store `expected.nc` (one `expected.T<n>.nc` per tool of a
split job) and `expected.verify.json` for the job `corpus/<case>/job.json`.
`cargo xtask golden --bless` rewrites them, and the diff is reviewed in the PR. CI runs goldens on
every Tier 1 platform plus `wasm32-wasip1` (via wasmtime).

---

## 11. The wasm boundary

* **Must compile to `wasm32-unknown-unknown`**: geom, mesh, tool, kin, job, ir, import, strategy,
  linking, post, gcode, oracle, reference, engine. CI job: `cargo xtask wasm-check`.
* Rules for those crates: no `std::fs`, `std::net`, `std::process`, `std::thread::spawn`, or
  `std::time::Instant` (no wall-clock time at all: `Host` offers only `read` and `write`; a report that needs the time would get it through a `Host` method). No C/C++ build
  dependencies (no `cc`, no `bindgen`), and no `getrandom`. No crate uses `rayon` yet; when one
  does, it sits behind a default-on `parallel` feature, which is off for wasm.
* I/O is bytes in and bytes out (`&[u8]` importers, `Host` trait in engine).
* **Native-only features.** A portable crate may have a feature that only native builds turn on,
  listed as `native_features` in its `[package.metadata.pathcraft]`: today `step` in
  `pathcraft-import` and `pathcraft-engine` (truck, which spawns rayon threads and whose panics are
  caught, §3). `cargo xtask layers` checks that such a feature is off by default, enables only
  optional dependencies, and is only turned on by another portable crate's native feature; the
  native-only walk does not follow it. `wasm-check` builds without it, and `pathcraft-import`
  refuses to compile it for wasm32.
* Native-only crates: `tokio` (if MCP uses it), `wgpu`/`eframe` (ui; eframe does have a web
  backend, but the browser build is a later decision), `rfd`, `clap`, and `serialport` if a
  sender ever lands.

---

## 12. Multi-axis design

PathCraft targets 3-, 4- and 5-axis milling; v1.0 machines in 3 axes, the 4th axis follows
(M6 indexed, M7 wrapped and simultaneous), then 5-axis (3+2, then simultaneous). A released,
proven 3-axis core comes before the tri-dexel oracle and rotary posts, and formats that are
multi-axis from M0 need no migration later. The rule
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
| Strategy trait | matches the operation's whole `ToolAxis` (`strategy::fixed_axis`), works in the workpiece frame | `Fixed(+Z)` | M6: indexed = the 3-axis strategies in a rotated frame. M7: wrapped strategies on an unrolled cylinder |
| Strategy output (§3) | `Toolpath { axis, chains }`, one fixed axis per toolpath | axis +Z | M6: one `Toolpath` per index position. M7: a `Pose`-based chain type for simultaneous work |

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
  `CommandError { code: "internal_panic" }`, and the session is not trusted afterwards: the MCP
  server and the desktop app clear it (`pathcraft_mcp::reset_after_panic`; §9, §9.1; the CLI
  runs one command per process). The open job and its undo history are kept (owner decision):
  edit commands swap in a new job only after the whole edit has succeeded, so a panic cannot
  leave it half-changed, and any G-code made from it still has to pass the oracle (rule 1);
  dropping it would only lose the user's unsaved work. Everything else (loaded parts,
  programs, caches) is cleared and loads again from its files.
  The `Host` writes output files atomically (temporary file, then rename) as a command's last
  step, so a panic can never leave partial G-code behind. wasm builds abort on
  panic, so the guard is a safety net only; the lints and input rules are the real defence.
  `tests::every_command_survives_empty_and_garbage_params` runs every registry command with empty and garbage
  params and asserts an error, not a panic.
* Errors are typed per crate (hand-written error types with a code and `Display`). The engine
  maps them to `CommandError { code, message, location }`.
* Strategies return `Result<Plan, StrategyError>` (`Plan`: the `Toolpath` and its diagnostics).
  An unreachable region is an `unreachable` warning that points at the operation and names its
  area and a point in it.
* Multi-axis input that a build cannot machine (tool axis, axis mode, rotary motion, rotary
  workholding) returns the shared code `unsupported_axis_mode` with a location, from job
  validation, `ir::validate`, the post and the oracle alike.
* The pipeline cannot write a program that failed verification, that is, one with a `block`
  finding ([oracle.md](oracle.md) §2, step 5). `job.run` returns the report and
  an error, and leaves the output file unwritten. `--unsafe-skip-verify` does not exist.
  The types carry it: `job.run` writes or returns G-code only from a `Verified`
  (`engine/src/verified.rs`). Only a passing `Judged` hands one out, and only `verified::judge`
  makes a `Judged`, by running the oracle on the exact text it keeps, so the report always
  belongs to the text that goes out. A new G-code output (a UI export, an MCP tool) goes through
  `write_if_verified` and so needs a `Judged`. `Host::write` itself still takes plain bytes
  (`sim.render_png` writes images), so review keeps G-code away from it.
* **No network.** The app, the CLI and the MCP server make no network calls: no telemetry, no
  update check. `deny.toml` bans HTTP and network client crates (`reqwest`, `hyper`, `ureq`, …) in
  every PathCraft crate, and tokio, if a front end ever uses it, runs without its `net`
  feature, so a slip fails CI. An update check would be a separate, opt-in owner decision.
  The one listener is the desktop app's control channel (§9.1, [control-protocol.md](control-protocol.md)):
  off unless `--control` is given, bound to 127.0.0.1 only, token first, `std::net` only.
  The file dialog's D-Bus call to the desktop portal (Linux, M2b.5) is a local session-bus
  message, not a network connection.
* **System libraries of the desktop app** are loaded at run time, never linked at build time:
  libwayland (winit, `wayland-dlopen`) and libdbus (rfd's desktop portal backend, M2b.5), so
  building the app needs no system library, no pkg-config and no C toolchain beyond
  wayland-backend's one small C file. GTK (rfd's `gtk3` backend: LGPL, linked at build time) is
  not used; a missing libdbus or portal makes the dialog fall back to `zenity`, and a dialog
  that cannot be shown at all is an error in the UI, with typed paths still open (§9.1).
* **Crash reports** are written locally only: error, stack trace, PathCraft version and platform.
  They contain no part data or file contents, and paths are reduced to file names. The user
  decides whether to attach one to an issue. The CLI (and with it the MCP server) and the
  desktop app install a panic hook that records the panic on its thread; the guard
  (`pathcraft_mcp::invoke_guarded`) writes one report per caught panic to `$PATHCRAFT_CRASH_DIR`, else `pathcraft-crash` in the
  temporary directory, as `crash-<pid>-<n>.txt`, and the `internal_panic` message names it.
  Command params never reach the report.
