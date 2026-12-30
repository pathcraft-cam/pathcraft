# PathCraft architecture

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

Status: the design as built on `main`; where something is planned, the text names the milestone
that adds it. Text marked **(proposed, open: Dn)** is a recommendation waiting for an owner
answer. It is not binding, and work that depends on it is blocked (see AGENTS.md, "Owner
questions"). Items marked **[ORACLE]** belong to the owner and cannot change without the owner's
approval (see AGENTS.md rule 1 and [oracle.md](oracle.md)).

This document holds decisions, constraints, invariants, formats and layers. Behaviour in detail
lives in the code: each module's `//!` docs (with its `//! Source:` note), the doc comments the
schemas in `schemas/` are generated from, and the tests.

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

**Send to machine (D148, the owner, 2026-12-27)** is no sender: the desktop app writes the
verified program, the bytes *Export* writes, to a file in its cache folder and starts the user's
own G-code sender with it, as a preference's command line with a `{file}` placeholder, started
directly (no shell). It is enabled exactly when *Export* is, reaches no network, exists in the
desktop app only (never in the CLI, MCP or the control channel, so no agent starts a program)
and leaves the file in place, since the sender may read it after PathCraft closes.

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
     pathcraft-nest      (nesting, `nest` feature)
          |
L1   pathcraft-job   pathcraft-ir   pathcraft-import
          |
L0   pathcraft-geom   pathcraft-mesh   pathcraft-tool   pathcraft-kin
```

| Layer | Crate | Contents | May depend on |
|---|---|---|---|
| L0 | `pathcraft-geom` | Vectors (f64, mm), `Pose` (point + tool-axis vector), rigid transforms, polylines with arcs, polygons with holes, offsetting (PathCraft's own, see below), boolean difference of regions with arcs (`geom::difference`), planar arrangement, triangulation, the medial axis of a region with its clearance radius (`geom::medial_axis`), robust predicates, `geom::m` for deterministic trig, the cancellation token of a command (`geom::cancel`) | external only |
| L0 | `pathcraft-mesh` | Indexed triangle mesh, STL read (binary and ASCII, from bytes) and binary write, the BVH over its triangles and the drop-cutter (§3, "Spatial index and drop-cutter") | geom, tool (the cutter profile) |
| L0 | `pathcraft-tool` | Cutter shapes, holder stack, tool data types; *data plus profile function* (§3, "Tool") | geom |
| L0 | `pathcraft-kin` | Kinematic chains: linear and rotary joints, axis directions, pivots, limits. Forward and inverse kinematics, rotary unwrapping (§5.1) | geom |
| L1 | `pathcraft-job` | Pure serde job model: parts, stock, setups, WCS, machine definition, tool library, operations (§3, §5) | L0 |
| L1 | `pathcraft-ir` | Machine-neutral toolpath IR (§4) | L0 |
| L1 | `pathcraft-import` | DXF, SVG, 3MF and STEP (§3) to geom/mesh; tessellation. Takes `&[u8]`, never touches the file system | L0 |
| L2 | `pathcraft-strategy` | One module per operation kind (`facing`, `profile`, `pocket`, `adaptive`, `chamfer`, `drill`, `engrave`, `vcarve`, `thread`, `dropcutter`, `waterline`, `zlevel`, `laser`) behind a common `Strategy` trait, plus the shared selection, track, slope and unreachable-material code, the area an operation cuts (`area`), a setup's in-process material (`material`), engagement geometry (`engagement`), feed modulation (`feed`), 3D rest machining (`rest3d`), a part's outline for nesting (`outline`) and the order-preserving parallel map (`par`, §10) | L0, L1 |
| L2 | `pathcraft-nest` | Nesting: an outline as the packer's polygon (`shape`, several regions joined by `bridge`), the packing onto a sheet with holes with sparrow on jagua-rs (`pack`, behind the `nest` feature, ATTRIBUTION.md "Nesting"), the layout check in `f64` (`check`) | L0, L1 |
| L3 | `pathcraft-linking` | Entries (plunge, ramp, helix), leads, retract policy, ordering, keep-down links, feeds within the machine's limits (`crates/linking/src/`) | L0–L2 |
| L4 | `pathcraft-post` | Post processors: IR to joint values (inverse kinematics) to text, driven by dialect data (§6) | L0–L3 |
| L4 | `pathcraft-gcode` | G-code lexer, parser and modal interpreter producing canonical motions (§7) | **geom only** |
| L4½ | `pathcraft-oracle` (in `oracle/`) | Simulator, verifier, analytic checks (§8) | **geom, mesh, tool, kin, gcode only** |
| L4½ | `pathcraft-reference` (`crates/reference`) | The part a 2D job is verified against without `verify_part` (§3, D36): the job's removals with its own selection reading, as a closed mesh | **geom, mesh, job, tool only** |
| L5 | `pathcraft-engine` | Command registry, session and undo, pipeline (strategy, linking, post, oracle), the session's caches of parts, plans and judged runs (§9, "Reuse"), diagnostics | everything below |
| L6 | `pathcraft-ui-egui` (`crates/ui-egui`), `pathcraft-mcp` (`crates/mcp`) | Front-end libraries: the egui shell and the MCP server. No CAM logic; they parse input and call commands. The UI crate is swappable | engine and job; geom and mesh for display, tool for the tool drawing (UI) |
| L7 | `pathcraft` (`apps/pathcraft`), `pathcraft-cli` (`apps/pathcraft-cli`) | Binaries: the desktop app, and the CLI (friendly subcommands for common commands, `call` for any registry id, `mcp` for the stdio MCP server). They provide the `Host` (§9) and the last-resort panic guard (§13); the desktop app runs the engine on a thread of its own (§9.1) | L6, engine, job (the machine library); eframe, winit and rfd (the desktop app) |
| — | `xtask` | `ci` (runs every gate below plus fmt, clippy, test and cargo deny), `consistency`, `layers`, `wasm-check`, `golden`, `verify-corpus`, `step-corpus`, `floors`, `assets`, `attribution`, `docs`, `site --check`; `roadmap` prints each milestone's progress; `affected` what a change can affect and which of the merge queue's gate jobs it needs; `acceptance` the controller acceptance sets; `fuzz` the fuzz targets; `dist` and `package` the portable zip and the installers; `site` writes the docs site to `target/site/` (§9, "The docs site") | anything (dev only) |

Notes on the layers:

* **The IR is L1, not part of L2 or L4.** Strategies and posts both depend on it, so it has to
  sit below both.
* **Imports are L1.** STL lives in `mesh` (L0) because the oracle needs to read parts.
  DXF, SVG, 3MF and STEP are heavier, carry more dependency risk, and the oracle never needs
  them, so they go in `import`.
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
  tests. A chain of the raw offset that fails to close is an error, never a wrong region
  (`crates/geom/src/offset.rs` says which pieces are dropped as uncertain).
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
* **The drop-cutter lives in `mesh`**, beside the mesh it reads, so that the strategies and the
  engine's previews share one copy; it reads the cutter's shape through
  `tool::Cutter::profile`, so `mesh` allow-lists `tool` at L0. It is generator code in a crate
  the oracle uses for its mesh type and STL reader, so the same common-mode rule applies: the
  oracle keeps its own BVH and sweep and must not call the drop-cutter or the index. Its
  deny-list names `drop_at`, `drop_many`, `for_each_in_xy`, `triangles_in_xy` and `ray_hit`.

### `cargo xtask layers`

* Reads `cargo metadata`. Each workspace crate declares
  `[package.metadata.pathcraft] layer = N` (and `allow = [...]` for the oracle, the reference,
  gcode and the L0 crates that build on geom). The oracle and the reference are `layer = 4.5` and must have an `allow` list that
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
crates/{geom,mesh,tool,kin,job,ir,import,strategy,nest,linking,post,gcode,reference,engine,mcp,ui-egui}/
apps/pathcraft/         # desktop app (L7)
apps/pathcraft-cli/     # CLI, including `pathcraft-cli mcp` (L7)
oracle/                 # pathcraft-oracle crate + tolerances.json   [ORACLE]
corpus/<part>/          # reference parts + expect.json  (floors only rise, but for an owner-approved
                        # lowering its `lowered` list records, D86; corpus/README.md)
tests/golden/<case>/    # expected.nc (expected.T<n>.nc per tool), expected.verify.json;
                        # <dialect>/ the same on each other dialect of the build
machines/               # machine definition data (*.json)
schemas/                # generated JSON Schemas of the data files and the commands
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
* Release binaries need nothing beside them: the machine library and examples are built in (§9,
  "Where the data comes from"), and on Windows x86_64 the C runtime is linked statically
  (`+crt-static` in `.cargo/config.toml`), so no Visual C++ Redistributable is needed.
  `cargo xtask dist` packs the host's portable zip, and `cargo xtask package` the installers
  (M5.29: a per-user NSIS setup, a `.deb` and an AppImage, with cargo-packager, a build tool
  listed in `ATTRIBUTION.md`). Every package carries the licence texts under `licences/`
  (`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`, `ATTRIBUTION.md`, the licences of egui's fonts,
  D45, the Hershey Fonts notice and `OFL.txt` of the bundled single-line fonts, D153, and jagua-rs's MPL-2.0 text with a note naming where its source is, AGENTS.md rule 5) and
  icons rendered from the one drawn in code; the Linux packages register the job type
  `application/x-pathcraft-job` (`*.pcjob.json`), and the app opens files given on its command
  line. xtask reads each package back and fails if a licence text is missing.

---

## 3. Job model (`pathcraft-job`, L1)

`pathcraft-job` holds pure data: `serde` and `schemars` derives and no behaviour beyond
validation (`crates/job/src/validate.rs`). Every field, its default and its range is in the
published schemas (`schemas/pathcraft.job-1.json`, `pathcraft.machine-1.json`,
`pathcraft.tools-1.json`) and in the doc comments of `crates/job/src/` they are generated from.
This section holds what the schemas cannot say: units, frames, the rules two implementations
must share, and the multi-axis shape.

**Units.** Every length is **millimetres** and every angle is **degrees** in files (radians in
code), with no per-job unit setting. The UI shows and takes lengths in mm, or in inches as a
per-user preference (feeds in in/min): a display setting only, so the job, every
command's parameters and results, the IR and the G-code stay in mm. A typed inch value is sent
as the value × 25.4 exactly, unrounded, and a value shown rounded and left alone is sent as it
was, never read back from its rounded text (§9.1). Inch programs (G20) are a dialect setting of
the post, independent of the display, and the oracle verifies them by parsing them back.
Conversion happens only at the import, UI and post boundaries, so the engine has one code path.

**Data file format.** Every data file (job `*.pcjob.json`, machine definition, tool library)
is JSON with a published JSON Schema generated by `schemars`; a corpus `expect.json`
(`"pathcraft.corpus-expect/1"`) is JSON read by xtask, with no published schema. One parser
serves files, CLI and MCP, which speaks the same JSON.

* Every file has a versioned `schema` field (`"pathcraft.job/1"`, `"pathcraft.machine/1"`,
  `"pathcraft.tools/1"`). Changing a format bumps the version (an owner decision, AGENTS.md).
  Until v1.0, an additive change extends the current version instead (D27): a new enum variant
  or a new optional field with a default, so every file that was valid stays valid with the
  same meaning. Changing a meaning or a default, removing or renaming something, or making a
  field required is a format change.
* Every parameter has a documented default in its schema. Defaults are part of the file-format
  version, so changing one is a format change.
* The schemas in `schemas/` are generated from the types (`crates/job/src/schema.rs`); a test
  fails when they drift, and regenerating them for anything but an additive change is a format
  change.
* Unknown fields are an error (`#[serde(deny_unknown_fields)]`), which follows from golden
  rule 2.
* A field that the operation's kind ignores is an error too, naming the field and the kind
  (D165, M2n.8): a step-down on a drill, a lead feed on a facing. Why: golden rule 2; the job
  would read as if the value took effect. Rejected: a warning, which keeps such jobs running but
  leaves the rule bent.
* Writing is deterministic: keys in a fixed order (struct order, `BTreeMap`/`IndexMap`, never
  `HashMap`), so saving the same data twice gives the same bytes (§10).
* Numbers round-trip exactly (`serde_json` feature `float_roundtrip`).
* Files may name their schema (`"$schema"`) for editor completion and validation. JSON has no
  comments, so machine and tool entries have a free-text `notes` field instead.
* Enums are written externally tagged in snake_case (`{"ref": {"id": "…"}}` or
  `{"inline": {…}}` for the machine, `{"fixed": [0, 0, 1]}` for the tool axis,
  `{"facing": {…}}` for the operation kind), except cutters and machine axes, which carry a
  `kind` field.

**The job tree** (`crates/job/src/job.rs`; names as written in files):

```text
Job { schema: "pathcraft.job/1", $schema }
├─ meta: { name, notes }                       # no timestamps, no user names (determinism)
├─ machine: { ref: { id } } | { inline: Machine }   # §5; an inline copy keeps a job portable
├─ tools: [{ id, tool: Tool, presets: [FeedPreset],
│            library?,                         # copied from the library it names (D119)
│            library_id? }]                    # its id there, where not `id`; needs `library`
├─ lasers: [{ id, laser: Laser }]                     # the laser operations' tools
├─ libraries: [name]                           # the tool libraries the job uses (D119)
├─ parts: [{ id, source: { path, sha256, format }, transform, units_in_file,
│            anchor,                           # the point its pose is expressed by (D87)
│            nest_rotations }]                 # the turns nesting may give its instances
└─ setups: [Setup]
     ├─ id, name
     ├─ flip: { of, about: x | y }             # the part's second side, turned over by hand
     │                                         # (D187; planned, M2o.5)
     ├─ stock: { shape: box | cylinder | from_part { part, offset } | from_mesh { source },
     │           material: aluminium | plastic { kind? } | wood { kind? } | pcb | other }
     │           # no kind: any plastic or wood (M2h.1)
     ├─ wcs: { register: G54..G59,
     │         origin: stock_corner { x, y, z } | stock_top_center | part_point | explicit,
     │         orientation }                   # defines the workpiece frame
     ├─ workholding: table | rotary { joint, pivot }
     ├─ fixtures: [{ name, shape: box { min, max }, frame: workpiece | machine }]
     ├─ clearance: plane { clearance_z, safe_z } | cylinder { clearance_r, safe_r }
     ├─ rotary_mounted: bool                   # a removable rotary unit is on the table (D44); default true
     ├─ verify_part: part id                   # what the oracle judges against (D30)
     ├─ verify_ignore: [{ polygon, top? }      # material left on purpose (D141)
     │                  | { outside_part: { margin } }]   # D190; planned, M2o.17
     ├─ nesting: { gap, keep_outs, flaws: [{ name, shape: box { min, max } }],
     │             instances: [{ id, part, placement: { offset, rotation_deg, axis } }] }
     └─ operations: [Operation]
          ├─ id (stable, user-visible, e.g. "op-3"), name, enabled, tool (a tools[].id,
          │                                        a lasers[].id for a laser operation)
          ├─ tool_axis: fixed [x, y, z] | indexed { joints }
          │             | wrapped { joint, radius?, walls? }
          │             | simultaneous { policy: radial | offset | lean | accessible }
          │                                        # default fixed +Z; §12, §12.1;
          │                                        # walls, offset, lean, accessible: planned, M7.31
          ├─ kind: facing | profile | pocket | adaptive | chamfer | drill | engrave
          │        | vcarve | thread | dropcutter | waterline | zlevel | laser_line
          │        | laser_fill | rotary_rough | rotary_finish   # the last two: §12.1
          ├─ geometry: { part, select: all | faces | edges | curves | regions,
          │             faces_sha256, overlaps: refuse | join, text }
          ├─ feeds: { rpm, cut, plunge, ramp, lead }   # mm/min
          ├─ heights: { top, bottom, step_down, allowance_xy, allowance_z }
          │                                        # overrides along the tool axis
          └─ linking: { entry: plunge | ramp { angle } | helix { r, angle, or_plunge },
                        lead_in, lead_out: arc { r } | line { length },
                        retract: full | minimum | keep_down }
```

The user's tool library (`pathcraft.tools/1`, D58; `crates/job/src/library.rs`) holds the job's
tool entries with a demo mark, notes and an optional `group` (the user's folder under the tool's
kind), under an optional `name`, the name a job's `libraries` and a tool's `library` give it. A
tool's `library` need not be among the job's `libraries`: the library may be missing on another
computer, and the job plans from its copies (D119). A tool added to a job is copied into it, so a job stays
complete on its own. A preset marked `demo: true` is demo data PathCraft ships, to be checked
against the tool maker's figures. T numbers are unique among a job's tools (`duplicate_id`); in
the library a tool's `number` is optional and may repeat, since a T number is a slot of the
machine a job runs on: a copy into a job keeps its number where no job tool has it and gets the
next one after the job's highest otherwise (`pathcraft_job::job_number`).

**Frames.** Three frames, each in mm:

* The **job frame** is where the parts are placed: a part's `transform` (row-major 3×4, default
  identity) maps file coordinates, after unit conversion, into it. Stock shapes, fixtures and
  part points are given in the job frame. The linear part must be invertible; a negative
  determinant mirrors the part (D43), and the engine reverses windings and arc directions so
  that a mirrored solid stays closed with outward normals. A drawing's transform may only turn
  it about Z, mirror it in its plane, scale it uniformly and move it (its arcs stay circular,
  its plane level and its face up); anything else is `unsupported`, a drawing turned face down
  (half a turn about X or Y) included: it is read along +Z, where that is a mirror, and an
  inlay's handedness is that of the drawing's plane (the transform's upper-left 2 × 2). The 2D
  operations count their heights from the stock top, so a drawing's Z does nothing: a drawing
  placed at a Z other than the setup's stock top gets an info diagnostic that names the unused
  offset (D192; planned, M2o.19), and placing the drawing on the top (its `anchor`, *Align with
  stock*) clears it. Rejected: a drawing's Z as the top its operations carve from, which
  changes what `heights` mean, and refusing the offset, which breaks the jobs whose drawings
  lie at z = 0. A part's `anchor` (D87) is the point its
  pose is expressed by: `file_zero` (the default), a point of the part's box in its own frame
  (file coordinates after unit conversion; `min`, `mid` or `max` along each of the file's axes),
  or a drawing's point of its `page`, the page its file names (an SVG's `width` × `height` from
  the `viewBox`'s corner, a DXF's `$EXTMIN` and `$EXTMAX`; a file that names none is an error at
  the anchor, never its box instead; M2m.13), so it moves and turns with the part. Its position is `M a + t`, where the transform `[M | t]`
  puts that point; a pose turned about the anchor keeps it there (`part.transform`'s pivot
  `anchor`, its step `place`, `part.pose`). The anchor only says how the pose is read and typed:
  `transform` alone places the part, so changing the anchor never moves it, and no plan,
  program or judged run depends on it (`engine::reuse` leaves it out of its key; `pose_tests`).
* The **workpiece frame** of a setup is defined by its WCS: `origin` (a stock corner, the stock
  top centre, a point of a part, or an explicit point, all resolved in the job frame) and
  `orientation` (a row-major 3×3 rotation from the job frame), with every rotary joint at 0.
  Strategies, the IR (§4), the posts' input and the oracle all work in it. `register` names the
  work offset (`G54`…`G59`) the program selects; in 3-axis work the G-code coordinates are the
  workpiece frame. A stock and coordinate origin need no operation (`strategy::setup_frame`).
* The **machine frame** is the machine's own coordinates (§5); a WCS origin in it comes only
  from the machine's `wcs_hint` or a measurement.

**A setup for a part's second side (D187; planned, M2o.5).** A part that is turned over by hand
and machined from its other side gets a setup with `flip: { of: <setup>, about: x | y }`
(additive, D27). `of` names an earlier setup of the job, and `about` the axis the workpiece is
turned half a turn about: X or Y of that setup's workpiece frame. The parts are turned for this
setup only: their `transform`s stay as they are, and every other setup reads them unturned. Its
stock is the earlier setup's result, what that setup's operations leave of its stock, turned
with the parts, so the second side is planned and judged on the material the machine really
holds. Workholding stays `table` and the tool axis +Z in the setup's workpiece frame: turning
the part over by hand needs no rotary joint. `wcs.orientation` does not say it; an orientation
that tilts the tool axis stays M6's (§12.1). Rejected: a half-turn `wcs.orientation` under
table workholding, which would give M6's field a second meaning; and a second part entry
turned over by its `transform` with only the stock carried over, which ties nothing to the
first side, so registration and the stock have no place to be checked.

A fixture's `frame` says whether it turns with the part (`workpiece`: clamps, vise jaws, chuck,
tailstock on a rotary) or stays with the machine (`machine`). Links and rapids must avoid every
fixture: the clearance surface clears the workpiece-frame fixtures and the oracle judges every
move against all of them. Linking also checks each rapid against what stays with the machine,
the machine-frame fixtures and a mounted rotary unit's body (D44, `linking::keep_out`, the tool
as the column of its radius above its tip); one that would enter a box is an error, never
re-routed. A machine-frame box is placed through the WCS origin's machine coordinates (the
machine's `wcs_hint`); without them it is an error. Rotary `workholding` turns the part with that joint; its `pivot` is the measured axis
position, overriding the machine's nominal one.

**Clearance is a surface, not a Z value** (golden rule 7). `clearance` is a plane (heights along
the tool axis in the workpiece frame) or, for rotary work, a cylinder about the rotary axis.
`safe_z` defaults to the highest of stock top and fixture tops plus 5 mm (clamps often stand
above the stock); `clearance_z` defaults to `safe_z`. Linking and posts read the surface,
never a hard-coded height, and rotary joints move only on it (§6).

**Rapid policy: strict.** XY rapids happen only at or above `safe_z`. Every G0 moves either
only along the tool axis (a retract, or a descent that stops 1.0 mm above the simulated stock)
or only across it at `safe_z`, never both: some controllers move each axis independently during
G0 ("dog-leg", [oracle.md](oracle.md) §2), and a single-axis or constant-height rapid cannot
dog-leg into anything. On a rotary setup a G0 may also move its axes in any order while the
whole tool stays on or beyond the clearance surface, and an index rotation is a G0 with the
rotary word alone (D64, §12.1). A laser setup's XY rapids, beam off, run at the highest focus
height on their way instead (**D161**, the owner, 2026-12-27): the head, `focus_distance` above
the focus, then stays at least that far above all stock, part and fixtures under the rapid's
dog-leg box, which the oracle checks on every rapid ([oracle.md](oracle.md) §2b step 4;
planned, M2m.10); each
rapid still moves along Z or across at one height, never both. `retract: keep_down` links (D77) are feed moves (G1, within the
machine's feed limits) between two consecutive cuts of one drop-cutter, waterline or pocket
operation, which the oracle checks like any cut. A link follows the drop-cutter surface of the
part plus its allowance, never a chord across it; beside a near-vertical wall a waterline link
instead runs across at the upper level, checked clear of the part like a loop's move, and
straight down onto the next level. A pocket link joins the last cut of a level in an area to
the next level's first cut only: across at the upper level inside the area that level left cut
(the zone, or a rest piece's tool-centre area), and straight down onto the next cut. Its ends lie at most three tool diameters apart, measured in the plane,
and its straight way in the plane stays inside the operation's boundary. No point of it lies
more than 0.01 mm below the lower of its two ends, both of which the operation's own cuts
reach, so no link move, level and rising ones included, cuts deeper below the stock top than
the deeper of those two cuts; the material it crosses may be uncut stock (across a band a
slope limit leaves out, or outside a waterline loop), and the oracle judges it as cut. A
waterline link joins two loops of one level or of consecutive levels only. Descending moves
run at the entry's feed (plunge or ramp) and no steeper than the entry may (the tool's ramp
limit for a plunge entry, the ramp's or helix's angle otherwise); level and rising moves run
at the cut feed. A link that does not meet all of these is not taken: the tool retracts fully,
and infos count those retracts by reason. Within a level, a pocket and a Z-level roughing join
their passes into one chain themselves, under every `retract`: the move between two passes stays
in the zone and within the stepover of the moves the same chain has cut at that level, so it cuts
no more than a pass at the stepover; passes no such move reaches keep their own entry and
retract. Rapids are the one move a machine makes at full speed
without thought, so their rule must be the simplest to verify.

**Keep-down rapids: `retract: minimum`** (the owner, 2026-12-11; D121). The strict policy stays
the default; `retract: minimum` is an operation's opt-in, and a setup with such an operation is
judged under the oracle's keep-down rapid policy ([oracle.md](oracle.md) §2 step 3) with the
owner's clearance `c` (`rapid_keep_down_min_mm`): every rapid that does not rise keeps `c` from
the simulated stock and the fixtures in every direction over its dog-leg box. Between two cuts
of such an operation, and from its last cut to the next operation's first when that one uses
`minimum` with the same tool and spindle (a spindle change and its dwell never run with the
tool in the cut), the tool rises straight up only to the lowest height that clears, by `c` and
a margin, the material and fixtures under the move across, grown by the tool's reach (the wider
of cutter and shank) plus `c`, and each holder section's bottom likewise by its radius plus
`c`, since a low rapid passes beside what a rapid at `safe_z` passes over. A tool without
holder data counts as of unknown width above its stickout (the owner, 2026-12-15; D123): its
holder face, tip + stickout, stays `c` and the margin above the setup's highest stock or fixture
point, because nothing else bounds a holder nobody described (the oracle sweeps only the holder
sections a tool states, M6.21); refusing `minimum` for such a tool was rejected. So do the parts
a tool's holder data does not describe (the owner, 2026-12-16; D124): from the stickout to the
first section, a gap between sections, and above the last section unless the data marks its
top as the spindle nose (the tool format has no such mark), for the same reason; refusing such
data and keeping the cutter's reach there were rejected. The tool crosses along
one axis and then the other, so each G0 still moves along one axis and its dog-leg box is a
strip, and descends. The material is the setup's in-process material as a bounded heightfield,
lowered by each chain as it is linked (`linking::minimum`), or the stock box where it cannot be
modelled. Where the lift would reach `safe_z`, the tool retracts fully; infos count both. The
oracle sweeps descents grown by `c` too, since "`c` in every direction" is the policy's whole
promise (D121, Q2 (b)), so linking stops every descent of every operation of such a setup, `full`
and `keep_down` ones included, at least `c` and the margin above the material and fixtures within
the tool's reach plus `c`: a drill's peck re-enters above the hole's rim. Rejected: judging a
straight-down descent as under the strict policy, which narrows that promise, and growing descents
sideways only. Fixtures keep the same `c` (D121, Q1 (a)), machine-frame ones and the bodies of
mounted rotary units included, and a `safe_z` that cannot keep `c` from them or the material is
`invalid_value` at `clearance/plane/safe_z`, naming what it is too close to. Every other setup
keeps the strict policy unchanged.

**Multi-axis fields are part of schema 1.** `tool_axis`, `workholding`, `clearance`, fixture
`frame`, cylinder stock and rotary machine axes exist from the first file version, with defaults
`fixed +Z`, `table`, `plane` and `workpiece`. A build that reads a value it cannot machine
returns `unsupported_axis_mode` with the JSON pointer; 4-axis support then adds behaviour, not a
file-format migration. This build rejects so: a `fixed` tool axis other than `[0, 0, 1]`, a
`wrapped` or `simultaneous` axis outside a rotary setup, an `indexed` axis outside a rotary setup (table workholding,
a joint other than the setup's, a machine with more than one rotary axis; §12.1), and a WCS
orientation that tilts the tool axis (a turn about +Z keeps the axis but is `unsupported`: a
rotated workpiece frame is not implemented yet). A rotary setup (rotary workholding with its
cylinder clearance, box or cylinder stock) is validated in full, planned and linked (§12.1);
writing its G-code from a job answers `unsupported_axis_mode` at `workholding.rotary` until
`job.run` posts and verifies it (M6.14; the LinuxCNC post writes rotary words, M6.13); cylinder
stock under table workholding is `unsupported_axis_mode`.

**Removable rotary units (D44).** A machine's rotary axis may be `removable` and carry its
`body` (a keep-out box in machine coordinates: the unit's housing and tailstock), and a setup
says whether it is `rotary_mounted` (default true; only a removable unit can be off). Table workholding with the unit mounted keeps the joint at 0,
writes no rotary word and treats the body as a keep-out; with it not mounted a rotary word is an
error. Rotary workholding requires it mounted.

**References and unsupported values.** A reference to a missing tool, part or machine is
`unknown_reference`. Values a build does not implement yet (STEP parts without the `step`
feature, edge selections, face selections for an operation that does not read faces, stock from
a mesh) are `unsupported`. A part is referenced by
path (relative to the job file) and sha256: a mismatched hash (`part_changed`) is a warning when
reading a job and an error when generating or running it.

**`Operation.kind` is a closed, tagged enum.** A new strategy adds a variant and a module, and
touches nothing else; the variant extends `pathcraft.job/1` (D27).

**Geometry selection.** The 2D operations (profile, pocket, adaptive, chamfer, drill, engrave,
vcarve, thread, laser_line, laser_fill) read the curves of a drawing (DXF or SVG), so their part
must be one; the 3D operations (zlevel, waterline, dropcutter)
machine a 3D part (STL, STEP or 3MF), the whole of it (`select` `all`; a drawing is
`unsupported` at `geometry/part`) or, for the waterline and the raster, faces of it ("Face
selections" below); the thread also takes a 3D part's cylindrical faces ("A thread's faces", D139). With several parts in the job, `geometry.part` names the
part. `select` is `all`, `curves` (indices over every curve of the file, closed and open, in the
order they start in the file) or `regions` (indices over the regions the closed curves nest
into, even-odd, in the order of their outer curves). The strategies (`strategy::planar`) and the
verification reference (`reference::select`) implement these rules independently (see "What a
2D job is verified against").

Closed curves that cross or touch (each other or themselves) bound no regions: every selection
that reads them as regions is refused with `crossing_curves`. The error's diagnostics list the
places (the first 20), each at a `curves` location: the curves' indices and the point in the
workpiece frame. With a `regions` selection whose numbering does not depend on the crossing
curves, the diagnostic `select_outer_curves` names the outer curves of the selected regions; a
front end may offer them, and nothing selects them for the user.

**Face selections (M2h.11).** `select: { "faces": [...] }` names faces of a 3D part, in any
order, none twice. A STEP part's entries are face indices, from 0: the B-rep faces the file
states, its solids in the order of the file's entity names and each solid's faces in the order
of its shell (`import::step`, `StepReport::face_triangles`; each face is a run of the mesh's
triangles, which a placement keeps). The order is read from the file and does not depend on the
tessellation. A mesh part (STL, 3MF) states no faces; its faces are its planar faces
(`mesh::planar`, M2h.8), the groups of coplanar triangles without the facets of curved surfaces,
which are not offered. Their order is the grouping's, so a mesh part's entries are triangle
indices, from 0 in the file's order: an entry names the planar face that holds that triangle,
any triangle of it. A triangle on no planar face, and a second entry on a face already named,
are `invalid_job` at the entry. Which face holds a triangle depends on the mesh alone (the
contract in `mesh::planar`), and a placement keeps the triangles' order; a front end records
each face's first triangle.

A face is known by its index (a mesh's by one of its triangles) alone, so the selection records
the file the entries count in: `geometry.faces_sha256`, the SHA-256 of the part file when the
faces were chosen (additive, D27), required with `faces` and refused beside any other
selection. **A selection is never counted in another file.** When `faces_sha256` differs from the part's `source.sha256`, the
job is invalid with `selection_stale` at the selection, until the faces are chosen again or the
selection is `all`; and a part file whose content is not the recorded one is `part_changed`
before any face is looked up. Reading the same file again gives the same faces, whatever the
part's transform. The check is on the file, not on a face's shape: a changed file invalidates
every face selection on it, and a change of the tessellation invalidates none.

One step maps faces into another file: *Replace file…* (D169, M2n.3). When it points a part at
a revised file, a picked face is carried only where the new file has a face of exactly the same
triangles, bit for bit in file coordinates, and takes that face's index there; every other
picked face leaves the selection with a warning naming the operation and the face, and an
operation left with no face is switched off (`enabled: false`), its selection set to `all`
(an empty or stale selection is invalid on an operation switched on), with a warning
naming it and its lost faces. A kind that needs picked faces (a 3D pocket, a chamfer, a thread)
has no `all`: it stays switched off and keeps its stale picks, which the validator accepts only
on an operation switched off, with a warning naming it; switching it on is refused until its
faces are picked again (planned, M2n.3; D171). Without the old
file's geometry every picked face warns. A moved file (the same SHA-256) keeps everything. Why:
the replace goes through, and nothing is cut from a face nobody picked; identical triangles need
no tolerance; the stale picks show the user what to pick again. Rejected: refusing the replace
while an operation would be left without a face, refusing a revised file while any face is
picked, keeping faces by index, which a CAD re-export renumbers, and removing an operation that
has no `all` in the replace's undo step.

Only an operation that reads faces takes the selection (`OpKind::reads_faces`: the waterline,
the raster (`dropcutter`, M2m.5), on a 3D part `profile`, `pocket` and `chamfer`, roadmap M2j, and the thread, D139; a strategy
that does not cut faces, `strategy::cuts_faces`, refuses them with `unsupported` at
`geometry/select`, naming itself); every other operation returns `unsupported` at
`geometry/select`, naming itself. Before
planning, the engine checks every index against the part's faces (`engine::faces`): a face the
part does not have, or any face of a part without faces, is `invalid_job` at the index. A
selection over a part with several instances in the setup is `unsupported`, as every index
selection is. `view.scene` gives a STEP solid's `face_triangles`, a mesh solid's `planar_faces`
(each face's triangles) and `faces_sha256`, from which a front end picks faces and records their
file, and `face_kinds` with `face_axis`: each face read against the setup's tool axis as
`strategy::picked` reads a picked one (floor, wall, slope, turned away, curved), with its normal
and the faces it shares an edge with, so that a front end picks a whole loop of walls or band of
slopes and never guesses a kind of its own; a setup on the table only, since a rotary setup's
operations each machine along an axis of their own (rule 7). The waterline cuts only where its cutter comes within a band of the selected faces, and
warns at each selected face no loop reaches (M2h.12; the rule and the band in
`strategy::waterline::faces`). The raster keeps a cutter location only where its cutter's contact
with the part lies on a picked face, a contact on an edge or a corner only when every triangle
there is picked (so a ball rolling over the edge at a picked face's foot never goes down beside
an unpicked wall), and warns at each picked face no pass touches (M2m.5; `strategy::contact`,
`strategy::dropcutter::faces`).

**A thread's faces (D139).** A `thread` takes a `faces` selection of a 3D part in place of a
drawing's circles: the faces are the wall of one hole or one boss, and the thread is cut on the
cylinder they lie on. On a mesh part a thread's entry may also be a triangle on a facet of a
curved surface, and then names the whole smooth surface that facet lies on: the curved facets
of `mesh::planar` joined by smooth edges (`PlanarFaces::surfaces`), so one pick names a
tessellated cylinder as one or two B-rep faces name a STEP part's. The cylinder is fitted to
the named faces' triangles (`mesh::cylinder::fit`): the axis across the facets' normals, the
section a circle through the vertices (a tessellation's vertices lie on the surface, so a STEP
part's cylinder is the file's), the side from the normals (towards the axis: a hole; away: a
boss). The faces are one cylinder when every normal lies within 0.01° of across the axis and
every vertex within 1e-3 mm of the fitted radius (the owner's values, D139); anything else
(a plane among them, two cylinders, a hole and a boss together) is `invalid_job` naming the
face. The checks before planning, in the workpiece frame: an axis other than +Z (within
0.01°) is `unsupported_axis_mode` (rule 7); faces that leave part of the circle about the axis
open (a rounded corner, a pocket's corner radius) are `invalid_job` naming how much they cover,
since the thread is a full helix (the gap is measured against the widest angle one of their
facets spans, `engine::faces::open_arc`); a `side` that contradicts the faces (`external`
on a hole, `internal` on a boss) is `invalid_job` naming the faces, not a warning (D132's user
override does not apply: a hole cannot carry an external thread); the faces' extent along the
axis sets `heights.bottom` and `heights.top` when the job gives none, and a given one outside
it is `invalid_job`.

**Picked faces of 2.5D operations (M2j).** `profile`, `pocket` and `chamfer` read a `faces`
selection of a 3D part through `strategy::picked`, which reads each face against the tool axis
(floor, wall, slope, turned away, curved) and projects the boundaries of the picked faces of one
kind along it. The faces fill in the operation's `side`, a chamfer's `width` and
`heights.bottom`, which stay the user's to change (D132): a value the faces contradict, and a
chamfer tool whose half angle is not the face's, is a warning naming the value the faces give,
and the operation runs with the user's value. The oracle judges the result against the part, as
for every operation on one 3D part.

A pocket's picked floors give its region and depth (D133): the region is their outer boundary
with islands where the part rises inside it, the depth their height, which is one per
operation (floors at several heights are `unsupported`); picked walls only widen the oracle's
target, and a sloped face is refused.

A profile's picked walls chain into closed loops by their shared edges, the side from their
normals and the bottom from their lowest point (D134); a loop that does not close is an error
naming its ends. `select: all` on a 3D part is the part's silhouette, the outline seen along the
tool axis (`strategy::outline`'s, without growing).

The oracle's target for these operations is their picked faces, as for the waterline (D135):
the reference counts their face selections (`reference::faces`), and leftover on other faces is
`unselected_leftover`. A front end that picks a pocket's floor picks the walls bounding it with
it, so they are the target too.

A chamfer on picked faces may bevel an edge below the stock top (D136): the cone above the edge
is read against the part and the in-process material, so a facing to the part's top and then the
chamfer plan, and anything standing within the cone's reach is an error with its place. A
chamfer on a drawing keeps the stock-top rule.

**Edge selections (D137, M2j).** `select: { "edges": [...] }` names B-rep edges of a STEP part
by index, counted by the import from the file and independent of the tessellation, with the
file's check value `geometry.faces_sha256` (additive, D27); only `chamfer` reads them, and a mesh
part has none. A chamfer on picked edges bevels a sharp edge the model keeps, its width the
operation's `width`, so the oracle judges it against the model with that bevel taken off, which
the reference derives from the job alone (D36). The strategy cuts only what that model covers
(`strategy::chamfer::edges`, M2j.16): closed loops of picked edges where a vertical wall below
meets a horizontal face above at the stock top, each bevelled as a drawing's edge; anything else
is `unsupported` with the reference's reason.

**Overlapping curves (D97).** That refusal is `geometry.overlaps` `refuse`, the default. With
`overlaps: "join"` (additive, D27; not yet implemented: the job's validation refuses it as
`unsupported` until the strategies read it) an operation that reads regions (profile `inside`
or `outside`, pocket, adaptive, chamfer, laser_fill) reads them as follows; every other
operation returns `unsupported` for `join`.

* Curves that cross, overlap or touch, transitively, form a group; curves closer than the
  oracle's touch tolerance (`curve_touch_mm`) touch. A curve in no group is read as without
  `join`, so a counter that touches nothing stays a hole.
* A group is read as the union of its curves' interiors, whatever their directions: the area
  SVG paints for separate overlapping shapes. Contact along an edge merges; contact at a point
  only leaves the regions separate.
* A group must not mix holes and solids. Each curve's even-odd depth is counted among the
  curves it does not cross or touch; a group whose curves differ in parity (a counter
  crossed by another letter's stroke) is `crossing_curves`, naming the hole's curve and a point
  of contact, since the union could not tell whether the counter stays open. Overlapping holes
  join as one hole.
* Two layouts the union cannot read unambiguously are `crossing_curves` too (D99), each naming
  the curve and a point of it: a curve in no group that lies inside two or more curves of one
  group (inside their overlap, it would be a hole of the union but a solid by its own depth),
  and a curve of a group that lies inside another curve of the same group, touching it (a
  counter touching its outline, even at a single point, which the union would fill). Refusing
  guesses nothing: the user separates the curves or draws the intended outline.
* A curve that crosses or touches itself stays `crossing_curves`.
* Curve indices stay in file order; regions are ordered by the lowest curve index in their
  outer boundary. Each group is reported as an `info` diagnostic, `curves_joined`, at the
  operation's `geometry/overlaps`, naming the group's curve indices.
* Nesting outlines (`setups[].nesting`) are read without `join`: nesting has no operation to
  carry the field.

Two words keep two numberings apart. A **curve** index is data and counts from 0
(`geometry.select`, a `curves` location). A **contour** number is what a message and the desktop
app show a person and counts from 1 (`strategy::contour_number`): "contour 3" is `curves: [2]`.

**Engraved text (D78, M5.4).** An `engrave` operation's geometry may be a `text` selection
instead of a drawing's curves (additive, D27): its content, `font`, `size` (the cap height in
mm), spacing, alignment and position in the setup's workpiece frame. The text is laid out into
curves that `engrave` follows as it follows a drawing's (`engine/src/text.rs`).

* `font` is a file stem. The engine resolves it under `PATHCRAFT_FONTS_DIR` through its host's
  file access, as `part.import` reads files, so the L0–L5 crates stay without `std::fs`, and
  then among the bundled single-line fonts (**D153**, the owner, 2026-12-27): the nine Hershey
  SVG fonts (`crates/engine/fonts/hershey/`) and those EMS fonts whose upstream licence is
  confirmed (**D163**), committed unmodified under rule 8's exception and built into every front
  end, wasm included (`engine/src/bundled_fonts.rs`). The EMS fonts' distributions (Inkscape's
  and Evil Mad Scientist's) carry only the unfilled OFL-1.1 template and no copyright line, so an
  EMS font is added only once its upstream font's licence file confirms OFL-1.1 and gives the
  copyright lines and Reserved Font Names that complete the notice; EMS Elfin, whose upstream
  Google lists under Apache-2.0, stays out. A font in the directory overrides a bundled one of
  the same stem. No font of that stem in either is a `font_missing` error naming the stem.
  Shipping our code-generated test font was rejected as crude next to the Hershey set, and
  shipping no font because text engraving should work out of the box.
* The file's extension chooses the reader: `.svg` is an SVG 1.1 font (`<font>` with `<glyph d
  horiz-adv-x>`, W3C SVG 1.1 §20), its path data parsed as the SVG import parses paths; `.jhf`
  is Hershey's fixed-column format. A stem with a file of each format is an error naming both,
  never a silent choice (rule 2).
* The reference derives no part for `engrave`, text included, so a setup with engraved text
  needs its `verify_part` (see "What a 2D job is verified against").

**Nesting.** A setup's `nesting` holds the instances of parts on its stock and the parameters
a packing keeps. The packing is a random search, so its result is data of the job: every
instance carries the `placement` stored for it, and G-code follows from the file alone (§10).

* An **instance** is `{ id, part, placement }`; instance ids are unique in the job. A
  `placement` takes the part as its `transform` places it in the job frame, turns it by
  `rotation_deg` about `axis` (a unit vector through the job frame's origin, counter-clockwise
  seen from its tip; default +Z) and moves it by `offset` (job frame, mm; default none). It
  moves a part in the plane of the stock only: `offset` is perpendicular to `axis`. This build
  places about +Z; another axis is `unsupported_axis_mode` (golden rule 7). The default
  placement leaves the instance where the part lies.
* **Every instance is machined by the part's operations.** In a setup, a part with instances
  is all its instances together, in the order of `instances`, and not the part where it lies:
  an operation's geometry, `verify_part`, the part a 2D job's verification is derived from and
  the scene read the placed instances (`engine::nesting`); `view.scene` says which of a part's
  triangles or curves are each instance's (`instances`), so the 3D view shows and picks each
  by its id. A part without instances in the
  setup is machined where it lies, and a setup without instances is machined as one without
  `nesting`. `select` `all` takes every instance. An index selection (`curves`, `regions`) on
  a part with several instances in the setup is `unsupported`; with one instance it reads as
  it does without nesting.
* **The parameters** are what a packing keeps, not what machining reads: `gap` (mm, 0 or more;
  the least distance between the material two instances keep, on top of the room the tools
  need), `keep_outs` and `flaws` (named shapes in the job frame, as a fixture's; what they
  cover of the stock, seen along the placements' axis, takes no part), and a part's
  `nest_rotations` (the turns in degrees an instance of it may have; default any). An
  instance's `rotation_deg` is one of its part's `nest_rotations`, up to full turns.
* **Validation.** `Job::validate` checks the parameters and every instance's id, part and
  placement (finite, the axis, the plane, the allowed turns), at most
  `pathcraft_job::MAX_INSTANCES` instances per setup, and that a setup with instances has a
  `box` stock (a `from_part` stock would follow the instances it should hold). Whether an
  instance lies on the stock needs the part's geometry: the engine refuses an instance whose
  bounding box reaches beyond the stock, seen along the axis, when it reads the setup's parts
  (`invalid_job` at the instance's `placement`). Then it checks the layout with the parts'
  outlines (`pathcraft_nest::check`, `engine::nesting`), the instances together with every
  part the setup's operations machine without instances, where it lies. Two parts that overlap,
  or come closer than the largest cutting diameter of the operations machining either, refuse
  the setup (`nest_layout` error naming both and the place): a profile of one would cut into
  the other, and the oracle cannot see it, since a 2D job's derived part (D36) counts a cut of
  one instance in another as material meant to be removed. Parts closer than the separation
  but at least that far apart, and instances on a fixture, a keep-out or a flaw, are
  `nest_layout` warnings; an instance in another's hole is `unsupported`. At most 20 problems
  are reported, then how many more; the check stops once the setup is refused.
* **Packing** (`job.nest`, `commands/nest.rs`, `pathcraft-nest`). The **separation** between
  the material of two parts, and between a part and a fixture's footprint, a keep-out or a
  flaw, is the largest cutting diameter among the operations that machine the packed parts plus
  the `gap` (a profile outside a part sweeps one tool diameter around it), or the command's
  `separation`; a part's material stays on the stock. A part turns by its `nest_rotations`, or
  by quarter turns when it has none. The sheet is the stock box with fixtures, keep-outs and
  flaws as holes: sparrow's placement search (its left-bottom-fill construction) on a jagua-rs
  layout, a number of attempts seeded from the job, never the clock. sparrow's strip-length
  optimiser is not used: its collision tracker takes no holes and its container is a plain
  strip. The owner accepted this placement search, without compaction, as v1's packing
  (2026-11-23). The outlines go to the packer as simple polygons that hold them (holes filled, arcs
  replaced by edges outside them, several regions joined by thin bridges between their nearest
  points, or by their convex hull where no bridge fits; `nest::shape`, `nest::bridge`), grown by
  half the separation plus a margin for the packer's `f32`; its placements are checked with the true
  outlines in `f64` before they are stored, as one undo step, with the setup's `gap` and the
  parts' `nest_rotations` when the command sets them (`gap`, `parts[].rotations`). A job given
  by path or inline comes back nested, or is written to `output` as `job.save` writes a job (the
  CLI's `nest`), only after the check. Parts that find no place are a `does_not_fit` error
  naming them.

**Operations.** Each kind's fields and defaults are in the schema; its algorithm, with its
source, in the strategy module's `//!` docs:

| Kind | Reads | Module | Notes |
|---|---|---|---|
| `facing` | the stock | `strategy::facing` | Flattens the stock top over its outline |
| `profile` | a drawing, or a 3D part's picked walls or silhouette (D134) | `strategy::profile` | `side` `outside` (default: the regions remain), `inside` (cut out) or `on` (the tool centre on the curves; the only side for open ones); tabs (below) |
| `pocket` | a drawing | `strategy::pocket` | Clears the regions, islands left standing, skipping the top levels where the setup's earlier operations left no material within the tool's reach (`cleared_levels`, an info; `nothing_to_cut`, a warning, when that is every level); with `rest`, only the material the setup's earlier enabled operations left in them (the in-process material below), an error when none comes before it; `feed_modulation` (off by default) scales each move's feed by its engagement (below), with `rest` on the material the earlier operations left; with `clears` (D79) it clears the floor of a flat-bottom `vcarve` later in its setup and takes that carving's part, regions and `bottom` and the wall allowance `(F − start_depth)·tan(angle/2)`, none of which it may set itself |
| `adaptive` | a drawing | `strategy::adaptive` | Clears the regions like a pocket, keeping every level move's radial engagement within `target_engagement_deg` (Stage A: offset passes with rounded corners and loops, D21); always plans on the in-process material, so it clears only what the earlier operations left; enters with its own vertical plunge pairs or where the tool is free of material (D71), so `linking.entry` other than `plunge` and the leads are `unsupported`; `feed_modulation` on by default |
| `chamfer` | a drawing | `strategy::chamfer` | Bevels the top edges (at the stock top; a `heights.top` other than it is `unsupported`) of the regions `width` wide with the flank of a chamfer mill or V-bit, the tip `tip_offset` below the bevel; `side` `outside` (default: the regions remain) or `inside` (the material around them); one pass, or passes of at most `step_down`; `heights.bottom` is not a depth but the floor the tip must clear, as is the stock's bottom; where the cone does not fit beside an edge, an `unreachable` warning with the place; where a wall is narrower than the bevels cut into it, a `bevels_meet` warning with the place and the edge's drop (the module's docs have the proof that the cone never enters the bevelled part) |
| `thread` | a drawing, or a 3D part's cylindrical faces (D139) | `strategy::thread` | An ISO metric thread (the ISO 68-1 basic profile of `major_d` and `pitch`, from its formulas) with a thread mill at every selected full circle, or on the cylinder a `faces` selection names (§3 "A thread's faces"): `side` `internal` (default: the circle is the drilled hole, between the minor and the major diameter) or `external` (a boss); `hand` and `direction` set the helix's sense (counter-clockwise exactly when inside equals climb) and whether it rises (exactly when counter-clockwise equals right-handed); the tooth's virtual tip on the fundamental triangle's tip; one helix turn per pitch from `heights.bottom` (the tip's lowest point) until the top tooth is half a pitch above `heights.top`, so the grooves centred above the top are cut at full depth and the last cut is in air (a `heights.top` below the stock top, material above the thread, is `unsupported`), at least one turn (a multi-form tool's shorter climb); `passes` radial passes; the helix at full depth from the tip at `heights.bottom` on +X (the anchor below), entered or left there straight along +X at that height, and a half-circle lead at the helix's slope at the top, then straight up at feed; linking's leads and entries are `unsupported`. Errors: a tool axis other than +Z, teeth other than 60°, a multi-form tool's pitch other than the thread's, a crest too wide for the pitch, or so narrow that it reaches past the deepest root (below; a crest narrower than the mating root's flat, P/8 on a nut or P/4 on a bolt, cuts the root deeper than basic, and on a bolt at least P/6 wide stays within the limit), a neck or tool roots that would cut the crests or meet a hole's or boss's drawn wall, a hole too small for the thread or the tool, a boss outside the thread, a shank that would meet the wall, a thread deeper than the tool's stickout, a ramp limit below the helix's lead angle; the allowances, `step_down` and the `ramp` and `lead` feeds are `unsupported`. **The thread's contract** (what the operation cuts, from the job alone, for the verifier, oracle.md §2c item 4): one thread per full circle among the operation's selected curves (the curves `drill` takes, the same circle test) whose diameter lies in `diameters` (each end widened by 1e-9 mm), its axis through the circle's centre in the workpiece frame along +Z; with a `faces` selection (D139), one thread on the cylinder the faces lie on, its axis that cylinder's (+Z), the cylinder's diameter in place of the drawn one, its side the faces' (a `side` that contradicts it is an error, and so is a `diameters` range that excludes its diameter), `heights` defaulting to the faces' extent along the axis and refused outside it; the ISO 68-1 profile of the operation's `major_d` and `pitch`, its `hand` (right: advancing along +Z while turning counter-clockwise seen from +Z) and its `side`; the circle's diameter bounds the crest and nothing else: around a boss the crest ends at min(D, the drawn diameter), inside a hole at max(D₁, the drawn diameter), so a blank made to its tolerance class (an M10 6g bolt's major diameter is 9.732–9.968) is no gouge (D116); the root may lie deeper than the basic profile's, its flanks run on, down to the deepest root `root_d` the owner set from ISO 965-1 (D116 (c)): a nut's up to H/8 past D (the fundamental triangle's tip; D has no upper limit), a bolt's down to d₃ = D₁ − H/6, so that a partial-profile thread mill with a small tip is usable (`reference::thread::root_d`, M5.58; the strategy's own reading `strategy::thread::deepest_root_d`, M5.59); the diameter must lie in [D₁ − 0.01, D) for a hole, (D₁, D + 0.01] for a boss, else the operation is an error. A selected curve that is not a full circle, or a circle outside `diameters`, is no thread and is skipped with a `not_threaded` diagnostic naming it (a warning for a curve named in `select.curves`, an info otherwise); a selection that leaves no circle is an error (`nothing_to_cut`). With c₀ the tool's lowest tooth's centre plane above its tip, c₀ = e + (d − neck_d)/2 · tan(form_angle/2), where e = crest_flat/2 for a flat crest or crest_r · (1/cos(form_angle/2) − tan(form_angle/2)) for a rounded one (the tooth count does not enter): the thread runs from z_lo = `heights.bottom` + c₀ − P/2 to z_hi = `heights.top` (default the stock top); its phase is the tip passing `heights.bottom` (mod P) on the +X half-plane, so the minor-diameter flat's middle lies at `heights.bottom` + c₀ + P/2 (mod P) on +X inside a hole and at `heights.bottom` + c₀ (mod P) around a boss. `job.run` gives the oracle these threads as `pathcraft-reference` derives them from the job (`reference::thread::setup_threads`, D33; `pipeline::thread_specs`), never from the strategy, whose own reading of the contract (`strategy::thread::targets`) an engine test holds equal to it, and verifies with `verify_threads`; a part derived from a drawing has no thread, so the setup needs a `verify_part` |
| `drill` | a drawing | `strategy::drill` | Full circles; G81/G82/G83 semantics as plain moves, each peck its own chain retracting to `safe_z` |
| `engrave` | a drawing | `strategy::engrave` | The tool's tip on the selected curves at `heights.bottom`, open curves as drawn and closed ones as loops, with an end mill, a V-bit or an engraver; cut into the stock top (a `heights.top` other than it is `unsupported`), the depth at most the flute length; one pass unless `step_down` is set, the points of all passes bounded (`too_large`); the allowances, the leads and a helix entry are `unsupported`; reports the line's width at the top (`cut_width`); every pass of a cutter narrower at its tip than its body ends with a feed straight up to the stock top, and the next comes down above the stock top (the oracle sweeps a rapid as the body's cylinder from the tip). With `onto` (a 3D part and a depth, M5.14, `engrave::projected`) the curves are projected along the tool axis (+Z only) onto that part: the tool rides on the part's drop-cutter surface (every cutter `engrave` takes: end mills, V-bits, engravers), lowered by the depth, so no point of it cuts deeper than the depth below the surface along the axis (with a cone the depth also sets the line's width, reported as `cut_width`); the shank and holder clear the part and the in-process material with the tool lowered; stretches without the part in reach, where the curve leaves the part (`off_part`) and where a wall holds the lowered tip above the surface under the curve (`unreachable`) are warnings with their places |
| `vcarve` | a drawing | `strategy::vcarve` | A V-bit follows the regions' medial axes (`geom::medial_axis`) at the depth where it is as wide as the region, `start_depth + (r − tip_d/2) / tan(angle/2)` for the clearance r, so its flanks cut the outline `start_depth` below the stock top (default 0) and sloped walls below it; above the start depth the cone cuts on at the bit's angle into the material beside the outline, which is an inlay plug's carving (D79), and the depth limits and the floor below stay measured from the stock top; a `heights.top` other than the stock top is `unsupported` (the depth limits and the width cut at the surface count from the material that stands). The depth is limited by the bit's cutting depth (its cone's height, at most the flute length) and by `heights.bottom` when given: where the walls ask for more the tool follows the axis at the limit (`depth_limited`, an info) and the strips it leaves along the walls are an `unreachable` warning, as is every place narrower than a tip flat. `heights.step_down` cuts in passes (default: one). Allowances, a `linking.entry` other than `plunge` and leads are `unsupported`. With `flat_bottom`, `heights.bottom` is required and is the carving's flat floor at the depth F below the stock top, which the bit must reach: the bit follows the axis only where it fits above the floor and the outline's offset curves by `tip_d/2 + (F − start_depth)·tan(angle/2)` with its tip on the floor (with a step-down, each level as a floor of its own, the levels half a step apart: an outline pass's tip lands where the level before left the material its spacing higher, so it cuts twice the spacing), so its flanks cut the walls down to the floor. The floor is cleared by the setup's operations before it: a `pocket` with the same `bottom` and an `allowance_xy` of `(F − start_depth)·tan(angle/2)`, and a `pocket` with `rest` and a smaller end mill for its corners (each one, with `clears` naming the carving, takes both from it). One operation has one tool, so the clearing is no option of `vcarve`; instead the carving reads the in-process material, carves with its tip on the floor what the end mills left in the floor's sharp corners, which no round tool reaches (within a corner allowance and a step of the bit), and reports each piece of the floor that still stands as an `unreachable` warning with its location (`strategy::vcarve::flat`). Every chain ends with a feed move up to the stock top: the oracle sweeps a rapid as the bit's body cylinder, which does not fit the groove. Without `verify_part` the carving is judged against the derived part (below). With `inlay: { of, glue_gap, depth, margin }` it is the plug of an inlay (D79): `of` names the pocket, an enabled flat-bottom `vcarve` in another setup, carved from the top or `start_depth` below it (D188, below), and the plug works on its own part, the pocket's drawing placed mirrored (same file, a transform of the other handedness). Before planning and verifying, the engine resolves the link into a plain flat-bottom carving (`engine::inlay`), which the reference judges as any other (D113): the pocket's V-bit, `start_depth = Df − glue_gap` (`Df` the pocket's floor depth), its floor `depth` below its stock top, and a drawing of its own, the pocket's selected regions read on the plug's part with their outline grown by `margin`, read even-odd (the margin less the design). What it derives may not be set on the plug (`invalid_value`); `glue_gap` below `Df` and `depth` at least `glue_gap` below the start depth are checked there, at their fields. A fit check compares the pocket's cavity and the plug's material, turned over into it, depth by depth from the derived shapes, and refuses an overlap past the oracle's `gouge_mm` (`inlay_interference`, which a tip flat causes at the corners); otherwise it reports the smallest gap (`inlay_fit`, an info) |
| `zlevel` | a 3D part | `strategy::zlevel` | Roughing level by level, never under an overhang; `rest` clears only what the earlier operations left (below); with `adaptive` (the `adaptive` kind's parameters) each level is cleared with adaptive passes on the in-process material of its layer, within `adaptive.target_engagement_deg` and entered as `adaptive` enters (D71), with a flat end mill; of a level's plans the morphed passes (one family from the stock's edge to the walls) are kept unless they cost more than 30 % more than the cheapest other plan, which is kept otherwise (**D152**, the owner, 2026-12-27); the offset passes' `stepover`, `pattern`, `angle` and `direction` changed from their defaults, `rest`, and a `linking.entry` other than `plunge` are then `unsupported` |
| `waterline` | a 3D part | `strategy::waterline` | Closed loops of the cutter-location surface per level |
| `dropcutter` | a 3D part | `strategy::dropcutter` | Raster on the cutter-location surface; `heights.top` and `step_down` are errors; `rest` as for `zlevel` |
| `laser_line` | a drawing | `strategy::laser` | A laser burns the selected curves on centre ("Laser operations" below) |
| `laser_fill` | a drawing | `strategy::laser` | A laser fills the selected closed regions with raster lines ("Laser operations" below) |

The 2D operations need `heights.bottom` (a drawing has no depth of its own), except `vcarve`,
whose depth comes from the bit and the region and whose `bottom` is only a limit (its floor, and required, with `flat_bottom`), and
`chamfer`, whose depth follows from its width and the tool's angle. Unset heights are
derived from stock and part: `top` is the stock top (waterline: the part's top), `bottom` the
part top plus `allowance_z` for facing, the part's lowest point for zlevel and waterline (never
below the stock bottom) and the stock bottom for dropcutter, and `step_down` a quarter of the
effective diameter, at most the flute length. Levels are spread evenly between top and bottom.
Not every shared field applies to every kind: a
drill reads only its top and bottom and retracts fully; facing has no wall allowance and no
leads; adaptive makes its own entries and has no leads; vcarve plunges, has no leads and no allowances; the 3D operations leave both allowances on the part and lead only into a waterline's
loops. The CLI and MCP reach every kind the same way: an operation in the job and `job.run`.

**An inlay below the stock top (D188).** An inlay whose pocket lies below the stock top, such
as on the floor of a dish, is made in the woodworker's order: the pocket is carved first, from
the faced top, with `start_depth` equal to the depth of the surface it belongs to; the plug is
glued in; the dish is then cut through plug and board together. Nothing has to be trimmed
flush inside the dish, and the reference derives the pocket as it derives any carving with a
start depth. For this, `inlay.of` accepts a pocket with a start depth (planned, M2o.8; a build
without it refuses the link at `inlay/of`). The pocket's floor depth `Df`, and with it the
plug's start depth `Df − glue_gap` and the fit, are then measured from the pocket's surface,
the depth of its outline, not from its stock top, and the fit check also holds the plug's
board against the material that stands above that surface. The other route stays planned
after it (M2o.9 to M2o.11, M2o.13), for signs on pocketed surfaces: the carving from a lowered
surface after the dish is cut (`heights.top` below the stock top, read against the in-process
material), with the glued plug trimmed flush.

**Stepover units.** A stepover is a fraction of the effective diameter where it sets how much
of the tool a clearing pass engages (facing, pocket, adaptive, zlevel), and a length in mm where it sets
the scallop a finishing pass leaves (dropcutter: `R − √(R² − (s/2)²)` for a ball). The schema's
descriptions and the UI's labels say which; a raster stepover above the tool's diameter is an
error that says it is in mm.

**The wall margin.** Profile, pocket and Z-level paths keep `strategy::WALL_MARGIN` (0.001 mm)
beyond the tool radius plus `allowance_xy` from the part. That is more than the posts' rounding
to 0.001 mm can move a path (up to 0.0007 mm), so no posted coordinate cuts into the part, even
below the gouge tolerance; the material it leaves is far below `tol.leftover`. Arcs the posts
cannot write exactly are written within the same margin (§6), and the waterline's check cutter
covers every rounded position the same way (`strategy::waterline`).

**Arcs stay arcs** (`strategy::track`). Profile and pocket loops are linearised only for
measuring (start, tab spans, rooms for leads), on the side away from the material
(`geom::Polyline::linearize_avoiding`); the chains follow the exact loop, its arcs passed on by
linking as IR arcs and written by the posts as G2/G3 (§6). Arcs with a radius below 0.05 mm or
above 5 m stay linearised.

**Tabs and tab placement** (D47). A profile's `tabs` (`count` per closed curve, `width` along
it, `height` above the bottom) are uncut spans: they add a level at their top, and below it each
tab span is skipped and every stretch between tabs is its own chain, entered beside a tab. The
placement rule, which the reference rebuilds from the job: on each closed tool-centre loop (the
regions offset by the tool radius plus `allowance_xy` plus the wall margin, or the curve for
`on`), linearised within 0.002 mm as above, starting in the middle of its longest straight edge
(the first on ties) and running in the cut direction, with loop length L and n tabs, tab k is
centred at (k + ½)·L/n and spans `width` along the loop.

* **A tab holds only where the cut has a wall on both sides.** What a tab leaves is the slot
  over its span less the discs the tool cuts at the ends of the stretches beside it. Where the
  loop turns more tightly than the tool is round, the wall on the inside of the turn shrinks
  to a point (the tool turning about a corner of the part: every tool position touches that
  one corner) or is cut away from both sides (a sharp corner of the loop, on the stock's side
  of an outside profile and on the slug's side of an inside one), and a tab there keeps
  nothing of it. A *turn* is an arc of the loop or a corner between two of its pieces (corners
  within 0.1 mm of loop are one). A turn of angle θ and radius R (0 for a corner) below twice
  the tool radius r takes wall on its inside: R·θ − max(R − r, 0)·θ along itself and, when R
  is below r, the stretch on either side where the tool beyond the turn cuts the wall
  (max(r − R, 0)·tan(θ/2) between straight legs). When that is more than a quarter of the tab
  width, the turn with those stretches is a *barrier*; slighter turns, such as the corners of
  a polygon that stands for a curve, are not.
* **Seats.** A tab lies within one *seat*, a stretch of the loop between two barriers. A tab
  whose span at the rule's place touches a barrier moves along the loop to the nearest place
  where it lies in a seat (backwards on ties), not before the end of the tab placed before
  it and not so far on that the tabs after it lose their room. A tab that the rule already puts in a seat stays there. When the
  tabs do not fit in the seats, the operation is refused (`invalid_value` at `tabs/width`); a
  loop of one region without any seat as long as a tab keeps its tabs at the rule's places,
  for the measure to judge.
* **Several regions on one loop.** A loop of an outside profile that goes around several
  regions (they are closer together than the tool, "Unreachable material" below) gives every
  region its `count` tabs, so none is cut free without one. A point of the loop belongs to the
  region whose outline is nearest; a region's *runs* are its points in loop order, of length Lᵢ
  together, and its tab k is centred at (k + ½)·Lᵢ/n along them. Its seats are its runs less
  the barriers and less the places where the tool does not touch its outline (the loop across
  the mouth of a gap), so a tab is never divided between two runs. A region with none of the
  loops around its group gets no tab and a `no_tab` warning; the uncut material between the
  regions holds it.
* **Every tab's wall is measured.** The wall a tab keeps is the length of the cut's wall, on
  the side of the material that remains (for `on`, the lesser of both sides), 0.05 mm inside
  the slot (r/60 for tools under 6 mm), that no tool position below the tab top reaches. On a
  straight wall it is the width less 2·√(2·r·0.05) (4 mm with a 6 mm tool: 2.9 mm). A tab that
  keeps less than a quarter of its width is refused (`invalid_value` at `tabs/width`, naming
  the region), rather than warned about: the user asked for the part to be held, and a
  program that cuts it free throws it at the tool.
* **What is joined to the stock is judged on the material as a whole.** A tab that keeps its
  wall may still join the part to nothing: `width` is the span of the path left uncut, so the
  tool cuts its radius into the tab from either end, and a tab no wider than the tool has no
  bridge across the cut; two parts whose tabs face each other hold only one another; another
  path may cut the stock behind a tab; what a tab reaches may be loose scrap. So the material
  at the tab top (the stock box less everything within the tool radius of a stretch cut below
  it) is judged as a whole, on a raster (`strategy::profile::land`):
  - *Land* is material at least min(0.5 mm, d/12) wide (the cuts are grown and the stock box
    shrunk by half of that).
  - *The frame* is the land outside the box around the cut, inside the stock box: the box,
    with sides along the axes, around every slot (the paths as if they had no tabs, swept by
    the tool), every piece's outline and the allowance left on the parts. Every piece of it
    counts. Nothing within the box is frame of itself: not a notch too narrow for the tool or
    the tongue left in a wider one, the fillet in an inside corner, the web between two
    parts, or what a tab leaves in a slot. Stock within the box (between the parts of a
    sheet) holds when land joins it to the frame.
  - Every selected region of an outside profile must be joined to the frame by land (its own
    material: what is inside its holes is not the region's). Of every
    piece a cut would drop (an inside profile's, the inside of a hole or of a closed curve),
    every bit beyond the cut's own width must be, and a bit narrower than land is not held.
  - Those that are not are named in one `tab_not_bridged` warning, which says so plainly when
    the cut leaves no frame at all (stock hardly larger than the part). It is a warning, so
    that jobs with such tabs still run.
  - The raster's cells are a quarter of the least land, larger above 8 million cells (a cut
    of about 335 mm square with a 6 mm tool) and never larger than the least land (beyond
    that the warning says that the cut is too large to check): material narrower than land
    never joins, material up to about two cells wider may be reported too.
* **Tabs need stock and a closed curve.** Tabs whose top is not above the stock's underside
  are refused (`invalid_value` at `tabs/height`); tabs the stock makes thinner than their
  height (the profile's bottom is below the stock) are reported in a `tab_not_bridged`
  warning. Tabs on an open curve of an `on` profile are refused (`unsupported` at `tabs`).
* **No leads with tabs.** Below the tab top every stretch begins and ends at a tab, where a
  line lead would run along the path over the tab and an arc lead beside it into the tab. A
  profile with tabs and a lead in or out is refused (`unsupported` at `linking`, naming the
  tabs), and a stretch between two tabs reports no room for a lead (`lead_room` and
  `line_room` 0).
* **A cut-out without tabs (D191; planned, M2o.18).** A profile that cuts a part free, with no
  tabs and no skin left under it (its bottom reaches the stock's underside), is reported by the
  generator as a `cut_free_without_hold` warning with its location, naming the operation and
  the piece it frees. It is a warning: a part held by tape or a vacuum table is cut this way on purpose,
  and the job still runs. Why: a part thrown at the tool is what the tab checks exist to
  prevent, and since the frame of such a cut is `scrap`, an info (D162), nothing else says the
  part comes loose. The code is the generator's own: the oracle's `part_not_held` (oracle.md
  §2, step 4b) judges a part its declared tabs do not hold and is unchanged, and the two stay
  apart (D33), so a count of the oracle's finding never changes meaning through a generator
  warning. Whether the oracle also reports a cut-out without tabs is the owner's to decide in
  the oracle's paths. Rejected: silence apart from the `scrap` info.

* **Tab shape (D149, the owner, 2026-12-27).** `tabs.shape` is `rect` (default) or
  `triangle`. A triangular tab's section along the loop is a triangle on the tab's span: it
  rises from the bottom at both ends of `width` to `height` at the middle, so it is defined by
  the fields a tab already has and needs no new value. The tool climbs and descends its flanks at
  feed; a flank steeper than the tool's `max_ramp_angle` (when the tool has one) is refused
  (`invalid_value` at `tabs/shape`, naming both angles). The reference reads the same triangle
  from the job. Its material is what a flat end mill leaves with its tip on the triangle along
  the tool-centre loop (the flat bottom reaches ahead of the centre on the rising flank, as at a
  rectangular tab's ends); material cut more than `gouge_mm` below that is a blocking `gouge`
  (**D150**, the owner, 2026-12-27), while a rectangular tab stays judged by the hold check
  alone. A triangular tab is therefore planned for flat end mills only (`unsupported` at
  `tabs/shape` for any other cutter), and its flanks are checked against the tool's ramp limit
  as the oracle reads it (`max_ramp_angle`, else 90° for a centre-cutting tool and 0° for one
  that is not). A warning only, as for a rectangular tab, was rejected because a flank cut too low
  weakens the tab with no further sign; the same block finding for rectangular tabs was rejected
  for now because it tightens a check existing jobs pass.

Placement and the wall measure are `strategy::profile::tabs`. The reference places every tab at the
rule's place, per region, without the move off a barrier and without shared loops, so it
excuses neither a moved tab nor the tabs of a shared loop: their material is reported as
`unexpected_leftover` (a warning).

**Unreachable material.** A round tool of radius r inside a region reaches its opening,
(T ⊖ r) ⊕ r, and working around it leaves its closing, (T ⊕ r) ⊖ r (T: the region with the
allowance applied; working around several regions, all of them together, so the gap between two
regions the tool cannot pass and a hole it cannot enter are part of the closing, and no path of
an outside profile runs between regions closer together than the tool). Pocket, inside profile
and Z-level report every piece of T minus the opening, outside profile every piece of the
closing minus T, larger than 0.1 mm², as an `unreachable` warning with its area and a point in
or beside it (`strategy::rest`). A drilled hole more than 0.05 mm larger than the tool is
`hole_larger_than_tool` (a warning with its centre, D48): a drill cuts its own diameter.

**What a 2D job is verified against** (D30, D36). The oracle judges every program against a
closed part mesh (oracle.md §1), and a drawing is not a solid. A setup's `verify_part` names a
3D part (STL, STEP or 3MF) of the finished shape, and when given it is what the oracle sees:
modelled independently of the strategies, it catches their mistakes, including a misread
`side`. A setup whose operations machine one 3D part is judged against that part. Without
either, the part is derived from the drawing and the operations: the stock minus what each
operation removes down to its bottom (pocket, adaptive and profile `inside`: their regions; profile
`outside`: everything outside them; profile `on`: a band of the tool diameter along the curves;
drill: the drawn circles; facing: everything above its bottom; vcarve: the regions' walls at
the bit's angle from the outlines `start_depth` below the stock top, down to the depth limits
or the flat floor; a sharp V-bit only, a tip flat needs `verify_part`). Every other removal goes straight down to a flat bottom, so a chamfer's
bevel has no derived part: a setup with an enabled `chamfer` is `unsupported` without
`verify_part`, at `verify_part`. No part is derived for `engrave` either: a setup with an engraving needs
`verify_part`, and without one the run is `unsupported` and writes no G-code. Operations
on several parts, or on 3D parts and drawings together, need `verify_part`. The run says which part it judged
against (a `verify_part` info).

* The derived part is built by `pathcraft-reference` (L4½, beside the oracle, an owner path;
  D36), which reads the job and the drawing, never the strategies or the toolpaths. It has its
  own reading of the selection rules (`reference::select`), so that a selection bug in
  `strategy::planar` shows up as a disagreement instead of a cut and a reference wrong in the
  same way; the engine test
  `the_reference_and_the_strategies_read_every_corpus_selection_alike` compares both readings
  on every corpus drawing. The reading of `side` is the job format's one meaning, shared by
  design, which is why a supplied part takes precedence.
* The derived part errs only towards leftover warnings, never towards missed gouges: arcs
  become polygons that never enter the removed side, and allowances leave material it calls
  removed. Every mesh edge has exactly two triangles, which the reference checks before the
  oracle does (`reference::derive`).
* **Tabs** (D47): the reference (`reference::tabs`) rebuilds each profile tab from the job's tab
  parameters and the placement rule above, and hands the oracle one ignore region per tab: the
  exact shape the tab leaves (the slot over the tab's span, minus the end discs the tool cuts
  on either side) with the tab's top, no margin. The oracle excuses leftover inside it up to
  that top and nothing beside or above it (oracle.md §2). To rebuild the tool-centre loop the
  reference may call `geom`'s offsetting for tabs only (its one exception to the deny-list,
  owner decision): a shared offsetting bug could at worst excuse leftover inside a tab-sized
  band, and ignore regions never touch a `block` finding, so it cannot hide a gouge, rapid,
  limit or envelope error. The engine test
  `the_reference_and_the_strategies_place_every_corpus_tab_alike` compares the reference's tab
  spans with the strategy's.
* **Declared regions (D141, the owner, 2026-12-27).** A setup's `verify_ignore` (additive, D27)
  lists polygons in the workpiece XY plane, each with an optional `top`, for material a job
  leaves on purpose, such as the frame around a 3D part cut out with tabs. The engine hands each
  to the oracle as an ignore region of that polygon and top, as it hands a tab's: it excuses
  leftover inside it up to its top and never a `block` finding, and every excused cell is still
  reported as `ignored_leftover` with its area and height. A polygon of fewer than three
  points, with a non-finite coordinate or crossing itself is `invalid_value` at its pointer.
  A finished model built in code for the corpus was rejected because a user with a real part
  could not do the same, and the frame left as `unexpected_leftover` because the answer to #103
  asks for the frame to be declared.
  Beside polygons, an entry may name everything outside the part's silhouette (D190; planned,
  M2o.17): `{ outside_part: { margin } }` (additive, D27), the stock outside the silhouette of
  the part the setup is judged against, seen along the tool axis and grown by `margin`, which
  is the frame around any cut-out, whatever its outline. It is excused and reported as a
  polygon's region is. Why: the frame round a disc took four hand-built polygons with arcs, and
  a margin 0.5 mm off showed as 143 mm² of leftover (#320, F17). Rejected: polygons only.

**3D operations on the part's mesh.** `job.run` imports the part, moves its mesh into the
workpiece frame once per setup, and plans every operation on it; the oracle judges the setup
against the same mesh (D30). Every 3D operation keeps at least the smaller allowance from the
part everywhere, `allowance_z` above floors and `allowance_xy` beside walls (each module's docs
give its rule). A finishing chain (raster, waterline) without `rest` does not read what earlier
operations left, so it ends with a feed straight up to the stock top: a rapid retract from the
surface would sweep the cutter's cylinder (as the oracle judges rapids) through material. A
`rest` raster reads it: it enters and leaves 1 mm above a bound of the in-process material under
the whole tool. Planning sizes are capped (`too_large`), never truncated.

**Slope regions** (D53, `strategy::slope`). `slope: { min_deg, max_deg }` limits a raster or a
waterline to where the part has that slope (a raster for the shallow part, a waterline for the
steep rest). A cutter position belongs to the region when its contact with the part lies on a
facet in the range (planned, M2m.8; **D160**, the owner, 2026-12-27): a position whose cutter touches no facet in
the range, beside the part or over a facet outside it, is left out, so a slope range never cuts
below the part's surface beside it. Two ranges that meet share the positions whose contact lies
on the dividing slope. (A footprint rule, every position whose footprint covers a facet in the
range, would cut a slot round a part's foot down to `heights.bottom` and can free the part.)
A contact on the range's border, an edge or corner between a facet in the range and one outside
it, where the cutter rolls over a part's edge, is kept only where the cutter beyond that edge
overlaps no stock (**D166**, the owner, 2026-12-28): over air it finishes the edge, beside stock
it would cut the slot. Why: with the strict border rule, M3's hemisphere (D53) dropped to
98.997 % coverage, its block's edge cells reachable only by rolling over the edge. Rejected: a
wider corpus block (the case stays unhandled on real parts), a lower D53 criterion, and a band
around facets in the range (a new number).

**What a 3D operation declares.** The oracle's `scallop_max` (oracle.md §3: "from the
operation") is, for the setup, the largest an enabled operation declares, at least the default
0.01 mm: a raster's cusp on a flat floor at its stepover, a waterline's on a vertical wall at
its step-down (a flat or bull-nose end mill's straight side leaves none). Z-level roughing
declares none. Slopes leave more (the effective stepover `s / cos θ`), which is what the
coverage metric measures.

**The allowance a setup is judged with** (D82). The oracle's `allowance_xy` and `allowance_z`
(the part + allowance its leftover and coverage compare with) are, for the setup, the smallest
of its enabled operations, an operation without one counting as 0 (a setup without enabled
operations: 0; `pipeline::final_allowance`). A roughing or clearing allowance is left for a
later pass, so it must not dilate the part the whole program is judged against and hide the
leftover that finishing leaves; a disabled operation cuts nothing.

**Feeds of 3D chains.** A steep 3D move can ask an axis for more than its `max_feed`, or a
descent for more than `max_plunge`, which the oracle and the post refuse. A controller would
only run slower, so `linking::limit_feeds` lowers such feeds explicitly to the most the limits
allow, and every lowered operation gets the info `feed_limited`. A lower feed is never less
safe: the oracle and the post still check every written feed. An error instead would force
every 3D job's cut feed down to the Z axis's limit on all its moves.

**Input formats and units.** v1 reads STL (`mesh`), DXF, SVG, 3MF and STEP (`import`); Gerber and
Excellon follow in v1.x. Every part has an explicit `units_in_file` (default mm), and import
converts to mm at the boundary (D2). Import always reports the part's bounding box as a diagnostic.
Units are never guessed: a DXF or SVG or STEP file whose units cannot be determined, or disagree
with `units_in_file`, is an error; `part.import` without `units_in_file` reads a file that states
its units in them and reports them, for the part to record. STL carries no units at all: an inch
file read as mm gives a part 25.4× too small that the oracle would verify against faithfully, so the
unit must be stated, and the bounding box lets the user see a wrong one. What each reader accepts,
ignores with a warning and rejects is in its module docs (`import::dxf`, `import::svg`,
`import::threemf`, `import::step`); every reader bounds its input (sizes, counts, nesting) and
rejects what it cannot read rather than skipping it silently.

**A drawing's curves are kept as arcs (D189; planned, M2o.2).** A curve of a drawing that is
not a circular arc (an SVG's Béziers, ellipses and skewed arcs) is imported as circular arcs:
biarcs fitted within the import's 0.001 mm (`import::svg::FLATTEN_TOL`), the fitting a shared
change in `geom`. Until that package lands the import replaces such a curve by chords within
the same distance and reports how many. Why arcs: within one tolerance they take orders of
magnitude fewer vertices than chords and lose no accuracy, and the chords of an ordinary sign
(two designs of 20 and 11 curves) overflowed three limits at once, the reference's face limit,
the medial axis's resolution and the in-process material's point limit (#320, F2 to F4 and
F20). The tolerance stays one fixed number; a per-part import `tolerance` in the job was
rejected. The reference's limit of 4 000 000 faces (`pathcraft-reference`, an owner path) is
not decided by this: if the oracle's package (M2o.1) finds it too small with arcs as well, the
number goes back to the owner.

**STEP import** (`import::step`). PathCraft's own reader of ISO 10303-21 (`import::step::part21`)
parses the file into a tree of entity instances, records and parameters, behind the `step`
feature, which `pathcraft-engine` turns on by default and which builds for wasm as well; a build
without it answers a STEP part with `unsupported` and the advice to export STL or 3MF. The owner
decided (D51, 2026-11-23) that this reader replaces the `ruststep` crate: ruststep's last release
needed the unmaintained `proc-macro-error` and panicked on oversized numbers, which the import
could catch only on native builds. PathCraft reads the solid's topology from the tree,
evaluates the curves and surfaces and tessellates the faces itself (D52), within
**0.01 mm** (`TOLERANCE_MM`, equal to the oracle's gouge limit, so the mesh's own error stays
within what verification judges anyway). A wrong mesh is as dangerous as a wrong unit, because
the oracle verifies faithfully against it. So nothing of the solid is skipped, every import is
validated, and any failure is an error that suggests exporting STL or 3MF:

* every face, loop, edge and vertex of the solid's shell is read with its curve or surface, and
  one that PathCraft does not read is an error that names the entity;
* every face the file declares (`ADVANCED_FACE`) appears in the tessellated mesh;
* the mesh is closed (watertight and manifold);
* the bounding box of the STEP geometry and of the mesh agree within the tolerance;
* the reader bounds what it reads (the file's size, its statements, the nesting depth, the
  length of lists and strings, the number of parameters), and an integer or real out of range
  is an error, never a panic; an entity instance that breaks the grammar is an error when the
  solid needs it or when it is one the import finds by keyword (a solid, a solid with voids, an
  assembly, a representation that refers to the solid), and a warning otherwise; a string whose
  control directive does not decode is read with U+FFFD in its place and a warning, and never
  hides its instance.

The reader computes no geometry and calls no transcendental function (reals are read by `std`'s
correctly rounded `str::parse`); every point of the mesh is PathCraft's own arithmetic through
`geom::m` (§10), so a STEP part's mesh is the same on every platform.
The STEP files it is tested on are real CAD exports from the corpus repository
(docs/workflow.md, "Corpus files", D50), never committed here; `cargo xtask step-corpus` imports
each at the pinned commit and holds a floor on how many import, every failure an error. Unit
tests and goldens use parts generated in code.

### Tool (`pathcraft-tool`, L0)

`pathcraft-tool` holds a tool's physical data (`crates/tool/src/lib.rs`): T number, name, the
cutter shape, `measured_d`, flute length, shank diameter, stickout, gauge length, flutes,
`center_cutting`, `max_ramp_angle` and the holder stack. The job's tool entry adds `id` and the
feed presets, because a preset names a job `material` and L0 cannot depend on L1. A preset
without a material is the tool's default (M2h.1), at most one per tool. Cutters are
written `{"kind": "flat", "d": 6}`, `{"kind": "ball", "d": 6}` and
`{"kind": "bull", "d": 6, "r": 1}`; a bull-nose's corner radius lies strictly between 0 and
d/2, so each shape has one spelling. The cone kinds are a cone from a tip flat up to a body
diameter `d`, with a cylinder above: `{"kind": "vbit", "d": 6.35, "angle": 90, "tip_d": 0}`,
`{"kind": "chamfer", "d": 12.7, "angle": 90, "tip_d": 1}` and
`{"kind": "engraver", "d": 3.175, "angle": 30, "tip_flat": 0.2}`. Every `angle` is the
**included angle**, between opposite flanks (above 0, below 180), as the tools are sold; the
tip is at least 0 and below `d`. `d` is every kind's largest cutting diameter; a measured
diameter applies to end mills only, since a cone's cut width comes from its angle and tip. The
thread mill is a row of form teeth on a neck narrower than them:
`{"kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.125, "teeth": 1,
"neck_d": 3.4, "neck_len": 12}`, with `d` the crest diameter, `form_angle` the tooth's included
angle (60 for ISO metric threads), a crest that is flat (`crest_flat`, 0 for sharp) or rounded
(`crest_r`), one of the two, `teeth` (1 for single-form) and, for more than one, their `pitch`;
`neck_d` is below `d`, the flute length covers the teeth and the stickout the teeth and the
neck. **A drill (D151, the owner, 2026-12-27)** is a kind of its own, `{"kind": "drill", "d": 5,
"point_angle": 118}`, with `point_angle` the tip's included angle (required: no default); only
the `drill` operation takes it, and a hole's depth is the tip's, as a drill cycle reads Z. The
oracle sweeps its cone tip and refuses any move in material that is not along the tool axis
(an oracle package of its own, before the kind). Until the kind lands (M2l.22, M2l.23),
`drill` takes flat end mills. Depth to the full diameter was rejected because the drill cycles
and the drill operation's `bottom` both read the tip, and keeping end mills only (no kind)
because a twist drill is the tool most holes are made with.

`Cutter::profile(ρ) -> Option<z>` gives the height of the cutter's lower envelope above the tip
at radial distance ρ, `None` beyond the radius; `Cutter::radius_at(h)` is its inverse, the
radius at height h, and `Tool::cutting_radius(h)` ends it at the flute length. For a cone of tip
radius a, half angle θ and body radius R: z = 0 to ρ = a, then z = (ρ − a) / tan θ up to R
(`crates/tool/src/lib.rs`, `Source:` note). Every strategy and the simulator reason with this
one function (the oracle re-implements its own copy, §2).

These functions rest on one invariant of every kind but the thread mill: the section only
widens upwards, so the tool is everything above its lower envelope within its radius. The
thread mill breaks it (`Cutter::is_undercut`): its section is R at each crest and narrower
between the teeth and on the neck. Its `profile` is still its lower envelope, the lowest
tooth's lower flank; `radius_at` and `cutting_radius` are `None` for it, and its exact radius
at a height is `Cutter::section_radius`, from `ThreadForm` (`crates/tool/src/thread.rs`,
`Source:` ISO 68-1). Every consumer that assumes the invariant refuses the kind with
`unsupported`: the drop-cutter, the in-process material, and every operation but `thread`.

Each operation decides which cutters it takes and refuses the others with `unsupported` at its
`tool` (golden rule 2). `OpKind::takes_cutter` lists every operation and cutter kind;
`Job::validate`, the strategies' `Context::from_job` and `strategy::plan` refuse a cutter the
operation's kind does not take (`crates/job/src/cutter.rs`), so no strategy models a cone as an
end mill. Facing, profile, pocket, adaptive and drill narrow it further when planned: they take flat end
mills only (a profile with `isolation` passes also V-bits and engravers), since they plan a flat floor at the tip and a vertical wall at the radius, which a
rounded tip would not cut. The 3D operations take flat, ball and bull-nose end mills (`zlevel`
with `adaptive` passes flat ones only: the engagement angle is a cylinder's). `vcarve` takes
V-bits only: its walls are the bit's flanks. `thread` takes the thread mill, and no other
kind does. `chamfer` takes a chamfer mill or a V-bit, whose
flank cuts the bevel. `engrave` takes the end mills, V-bits and engravers: the line it cuts is
as wide as the cutter is at the depth (`Tool::cutting_radius`), which the run reports
(`cut_width`). The oracle is given the job's tools a program can call
(`pathcraft_job::some_operation_takes`: every cutter kind), so a job that lists a tool of
a kind no operation cuts with is verified as without it, and a program that calls one is
blocked as `unknown_tool`.

**Lasers.** A laser head is a kind of tool of its own, `pathcraft_tool::Laser`
(`crates/tool/src/laser.rs`), not a cutter kind: it has no flutes, shank, T number or ramp
limit, and a cutter has no beam. A job and the tool library list lasers in `lasers`, beside
`tools` and in the same id space, so an operation's `tool` names either:
`{"id": "diode", "laser": {"name": "5 W diode", "spot_d": 0.2, "focus_distance": 20}}`.

* **Tool point.** A laser's tool point is the beam's focus, and its tool axis points from the
  focus back along the beam. A path at focus on a surface has its poses on that surface,
  whatever the axis; work out of focus moves the tool point along the axis. `focus_distance` is
  how far the head's lowest point stays from the tool point.
* **Power** is a fraction of the machine's full power from 0 (the beam off) to 1, in the tool,
  the machine, the strategy output and the IR. It is what a controller commands (a PWM duty
  cycle), so it needs no calibration, and only the post scales it, to the S value of the
  machine's `laser.s_full` (§5). The laser's `power_min` and `power_max` and the machine's
  bound the power of a burning move; 0 is always in range, and nothing is clamped.
* **One head per operation.** Every operation kind works with the spindle or with the laser
  (`OpKind::head`). A spindle operation given a laser, and a laser operation given a cutter,
  are `unsupported` at the operation's `tool`, from `Job::validate` and from the strategies'
  `Context::from_job` (`crates/job/src/head.rs`). `laser_line` and `laser_fill` work with the
  laser; every other kind with the spindle.
* **Laser operations** (M5.13; `crates/strategy/src/laser/`, module docs). At a fixed focus
  height (`heights.top`, default the stock top): `laser_line` burns a drawing's curves on
  centre at `power` and the cut feed, in `passes` with the focus lowered `focus_step` after
  each (engraving: one pass; cutting: several); `laser_fill` fills its closed regions with
  raster lines `spacing` apart (default half the spot, so every point lies within half a spot
  of a line) at `angle`, back and forth with `overscan` at power 0 beyond each line. Their
  `feeds.rpm` is 0 and `feeds.plunge` is the focus steps' feed; a cutter's fields (a bottom,
  a step down, allowances, leads, a ramp or helix entry, keep-down links) are `unsupported`,
  never dropped. A laser operation is planned with its own context (`LaserContext`, no cutter
  stands in for the laser) and linked by `link_laser`: up to the highest focus height on the
  way, across and down to the focus by rapids, the beam off (D161, §3 "Rapid policy"; planned, M2m.10); beam feeds are never lowered to the machine's limits (with
  dynamic power a lower programmed feed burns more), and one above them is an error.
  `laser_line` with `onto` (a 3D part and a focus tolerance, M5.15,
  `strategy::laser::projected`) projects the curves along the tool axis (+Z only) onto that
  part and keeps the focus on its surface under them, `focus_step` below it after each pass.
  Because the feed is never lowered, the focus climbs and falls only as fast as the machine's Z
  axis follows at the beam feed: where the surface is steeper it is held above the surface,
  never below it at the samples, every half spot along the curve (`focus_slope`). Where it lies further than the tolerance from the surface the
  line is out of focus (`focus_error`), and where the curves leave the part nothing is burnt
  (`off_part`); each is a warning with its places.
* **One head per setup.** A setup's operations all work with the spindle, or all with one
  laser: its program runs on the controller in one mode (GRBL's laser mode is off for a
  spindle and on for a laser), and the oracle judges it as a cutter's or as a laser's. A setup
  that mixes them, or two lasers, is `unsupported` (`Job::validate`). A laser setup's program
  is verified by `verify_laser` (oracle.md §2b): the reader's laser mode, the machine's power
  range and `s_full`, the head against the stock (a laser removes nothing the oracle models),
  and the drawing the operations select, read from the job and the drawing, never from the
  toolpaths (`crates/engine/src/laser.rs`).

`measured_d` is PathCraft's answer to controller wear compensation. To hold a dimension as the
tool wears, the operator measures the cutter, enters the value and re-posts. Strategies, post
and oracle all use the same effective diameter, so the verified path is the cut path (a
bull-nose keeps its nominal corner radius). PathCraft never emits
G41/G42 (§6), because then the controller would offset the path by a radius from its own tool
table that the oracle never sees.

### Spatial index and drop-cutter (`pathcraft-mesh`, L0)

`Bvh` (`crates/mesh/src/bvh.rs`) is a bounding volume hierarchy over a mesh's triangles. Its
build is a pure function of the mesh, and every query (`for_each_in_xy`, `triangles_in_xy`,
`ray_hit` for picking in the 3D view) answers in a fixed order, ties to the lowest triangle
index, so a result equals a linear scan's.

`DropCutter` gives the lowest tip on a drop line at which a flat, ball or bull-nose cutter, or
a cone cutter (V-bit, chamfer mill, engraver; M5.14), touches the mesh without penetrating it,
with its contact (vertex, edge or facet), by the inverse tool offset (Choi and Jerard,
"Sculptured Surface Machining", 1998), on one thread (L0 builds for wasm, §11). The cutter
drops along its axis, any unit vector (M7.9): +Z on the mesh as it is, any other axis on the
triangles' coordinates in an orthonormal frame about it, the index queried about the drop line;
`above_along` takes +Z only and is `unsupported_axis_mode` otherwise. Queries and results are 3D
points. No contact within the cutter's radius is `None`, the strategy's case to report.
`DropCutter::above_along` certifies, rather than samples, that the cutter location stays at or
below a height along a horizontal segment. The tests compare the drop-cutter with a dense
sampling reference and with the oracle's own, independently computed opening
(`the_drop_cutter_matches_the_oracle_opening_on_ten_thousand_points` in `crates/engine`); the
bounds and the method are in `crates/mesh/src/dropcutter.rs`.

### Strategy output (`pathcraft-strategy` → `pathcraft-linking`)

Every strategy returns the same type (`crates/strategy/src/lib.rs`), and linking is its only
consumer. It is the interface the strategies share, so a change to it is a shared change
(AGENTS.md, "Parallel agents"):

```text
Toolpath { axis: UnitVec3,            # one tool axis for every chain (workpiece frame)
           chains: [Chain],
           reorder: bool,             # linking may reorder the groups to shorten rapids
           links: [Link] }            # keep-down links offered between consecutive chains, at
                                      # most one after each; empty unless the operation asks
Link     { after: usize,              # the chain it leaves; it leads onto the next one
           exit: usize,               # that chain's last points it replaces (its exit)
           points: [Vec3] }           # the link's points; the last is the next chain's first
Chain    { points: [Vec3],            # tool-tip positions; entered at points[0], fed through all
           bends: [Straight | Arc { center: Vec3, ccw: bool }],
                                      # the shape of each move; an arc lies in the plane normal
                                      # to `axis`; a helix when its ends differ along the axis
           material_top: f64,         # highest remaining material under the entry, along axis
           enters_material: bool,     # the entry lowers the tool into material
           dwell: Option<f64>,        # seconds at the last point (drill dwell)
           group: usize,              # consecutive chains of one group stay together, in order
           entry_room: f64,           # how far the centre may move from the entry at depth
           waste: Option<Side>,       # side of the travel where a lead may go
           lead_room: [f64; 2],       # largest lead-arc radius at the first and last move
           line_room: [f64; 2],       # longest straight lead before the first, after the last move
           feed_scale: [f64],         # factor on the cut feed per move; empty: 1.0 for every move
           power: [f64] }             # a laser's beam power per move, 0 to 1 of full power;
                                      # empty: a cutter's chain
```

A move's feed is the operation's cut feed times its `feed_scale`; entries, leads and links keep
the operation's feeds. The IR carries the result as each move's `f`, and the post writes F only
where it changes. Linking caps it within the machine's limits
(`max_cut`, each axis's `max_feed`, `max_plunge`) with the info `feed_limited`, which names the
first capped move. Feed modulation (`strategy::feed`, after Bae et al. 2003) sets the scales so
that each move's largest chip, from its highest engagement on the material it cuts, is the chip
of a straight cut at the operation's stepover, within 0.2 to 3 times the cut feed; a bound that
binds is the diagnostic `feed_scale_bound`. It changes no path, only feeds.

A laser's chain gives a `power` for each of its moves (0: the beam off, as on a raster line's
overscan), and its points are the beam's focus (§3 "Tool"). Linking never drops a power: it
links a laser's chains only with `link_laser` (§3 "Laser operations"), never as a cutter's.

The strategy measures, linking decides: a strategy reports the room it knows about
(`entry_room`, `lead_room`, `line_room`, `waste`), and linking chooses the entry, leads and order
within it, or returns an error naming the room it lacks. Strategies never add entries, leads or
rapids. A tool that cannot plunge needs a ramp or a helix; a plunge into material needs a tool
that cuts at its centre. A helix with `or_plunge` (D164 (b)) is the one exception to the error:
where an area's first cut lacks the helix's room and the tool cuts at its centre, linking plunges
there and says so in an info (`helix_plunged`); `op.add` writes such a helix into a new pocket or
Z-level roughing that names no entry (`engine::new_op`, D155, D164 (a)), and the format's default
for a job without `entry` stays a plunge.

**Fixed-axis by design.** One `axis` holds for every chain; points are tip positions,
`material_top` is a height along the axis, and `waste` is a side in the plane normal to it,
the plane the arcs lie in. That covers 3-axis work and indexed 3+1 (an indexed operation's
`Toolpath` has +Z of its operation frame as its axis, the part turned to its index; §12.1). Simultaneous and wrapped work (M7) needs a `Pose` per point and
clearance as a surface: its chain type is `strategy::PoseChain`, a `Pose` and joint hints per
point, with its room (the material above its entry, the waste side and the lead room)
measured along each point's tool axis and on the plane its leads are laid out in, never along
a fixed axis; its moves the IR's in a `Simultaneous` block (§4), checked on the machine's
kinematic chain (`crates/strategy/src/pose.rs`). Until a strategy plans such work, strategies match the
full tool-axis policy and return `unsupported_axis_mode` for the rest (golden rule 7, §12).

**In-process material (strategy input).** A strategy's `Context` carries the setup's material
before its operation (`strategy::material::InProcess`): the stock box (round stock on a rotary
axis, D117: the cylinder in it, read in its round section) and the cutting chains of the enabled
operations before it in the same setup, in order, each with its tool. The engine's
pipeline fills it for the operations that read it (`strategy::reads_material`: every pocket
(the levels it skips, rest machining, feed modulation), adaptive clearing, as its own kind or as `zlevel`'s passes, and
drop-cutter finishing, whose shank and holder clear the material, `zlevel` with `rest`, a
`flat_bottom` vcarve and an `engrave` projected `onto` a part) and leaves it out for the others, so no other plan can depend on
what came before it (§9 "Reuse"); nothing is computed until a strategy asks for a view: the
section at a height (planar regions) or a heightfield on a capped grid. The model is conservative: every
approximation removes less than the tool did, and only the strategies' chains count (entries,
leads and links cut more), so it never holds less material than the stock has; each view states
its tolerance above the true material (`crates/strategy/src/material/`). It is generator code and
shares nothing with the oracle's simulation (D33). Views and cuts along an axis other than +Z are
`unsupported_axis_mode`. On a rotary setup the material also lacks what the operations at the
setup's other index positions cut (§12.1, `strategy::material::carried`). An operation's `rest` option (default false) machines only the material
the earlier enabled operations of its setup left (`strategy::rest3d` for the 3D kinds); with none
before it, it is an error, since the option could change nothing.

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
  | Laser      { tool: ToolId, mode: Dynamic | Constant | Off }   # arms or disarms a laser
  | Move(Move)
  | Reorient { axis: UnitVec3, hint: [JointHint], to: Vec3 }   # indexed rotation; starts and ends on the clearance surface; `to` is the tip after the turn
  | Cycle(DrillCycle)          # high level; post emits G81/G83 or expands to G0/G1
  | Pause { reason }           # optional stop / manual tool change
  | Comment(String)            # ASCII-sanitised by the post

Move {
  kind:  Rapid | Feed { f: f64, class: Cut | Plunge | Ramp | LeadIn | LeadOut | Link }
       | Beam { f: f64, power: f64 },              # a laser's feed move; power 0 to 1 of full power
  shape: Line | Arc { center: Vec3, normal: UnitVec3, ccw: bool, turns: u32 },   # helix = arc with Δ along normal;
                                                     # start = end in the plane: a full turn (as in G-code)
  to:    Pose { p: Vec3, axis: UnitVec3 },
  hint:  [JointHint],                                # usually empty
}
JointHint { joint: JointId, deg: f64 }   # unwrapped rotary angle the strategy intends (winding
                                         # number on continuous axes, choice between IK solutions)

DrillCycle { holes: [Vec3], r_plane: f64, depth: f64, peck: Option<f64>, dwell: Option<f64>, retract: ToR | ToInitial }
```

* **Feed `f`** is the tool-tip speed relative to the workpiece, in mm/min, for every move. Posts
  convert it to what the controller needs: plain `F` for moves without rotary motion, inverse
  time (`G93`) or the dialect's rotary feed mode otherwise.
* **Laser work.** `Laser` puts the laser `tool` (an id of the job's `lasers`) in the cutter's
  place until the next `ToolChange`, and arms or disarms it: `Dynamic` scales the power with the
  actual speed along the path, so the beam is off at rest (GRBL's M4 in laser mode); `Constant`
  holds it whatever the speed (M3). A laser's feed moves are `Beam` moves with their `power`
  (§3 "Tool": a fraction of full power, 0 the beam off), and its rapids never burn. Its poses
  are the beam's focus. A dialect without a laser mode returns `unsupported` for a program
  that holds any (LinuxCNC); GRBL 1.1 writes it in its laser mode (§6).
* **Interpolation.** A `Line` moves the tip on a straight line in the workpiece frame while the
  tool axis turns along the great circle from the start axis to `to.axis`. Controllers interpolate
  *joints* linearly, which is a different path once a rotary joint moves. The post subdivides such
  moves until the joint-linear path is within `linearize_tol` of the IR path, and the oracle
  checks the joint-linear path that was actually emitted ([oracle.md](oracle.md) §2).

Invariants (checked by `ir::validate`, which runs in debug and in the pipeline):

1. The first `Move` is preceded by a `ToolChange` and a `Spindle`, or by a `Laser`. A laser and a spindle never mix: no `Laser` while the spindle runs,
   no `Spindle`, `Feed` move or `Cycle` with a laser in the cutter's place, no `ToolChange`
   under an armed laser. A `Beam` move needs an armed laser, and the program ends with the
   laser disarmed.
2. `axis_mode` constrains the axis: `Fixed` ⇒ the axis is constant in the block. `Indexed` ⇒ it
   changes only through `Reorient`. `Simultaneous` ⇒ it may change on any move.
   **`Fixed` blocks hold `axis == +Z` with empty hints.** `Indexed` blocks turn the axis only by
   `Reorient`, every move keeping the axis of the last one (or the block's start), and hints
   name the machine's rotary joints (`ir::validate_with_joints`). A rotary joint turning alone
   carries the tip round its axis, so a `Reorient` holds the tip's position after the turn
   (`to`, workpiece frame) and the next move starts there. In a `Simultaneous` block a `Line`
   turns the axis along the great circle, so its two axes are not opposite, an arc turns it
   with the tip (invariant 3), and hints name the machine's rotary joints; it holds no
   `Reorient`. Only on the machine's kinematic chain is such a block judged in full
   (`ir::validate_on_chain`, which the strategy output's pose chains share; `ir::validate` alone
   refuses only exactly opposite axes of a line): every pose is reachable and the joint turns
   the way each move turns the tool: a line the short way along its great circle, an arc by its
   sweep about the joint's direction (an arc whose axis turns about another line is an error).
   A hint fixes the turn count where the nearest angle would not, as at the end of an arc over
   half a turn. The post and the engine judge a program with a `Simultaneous` block on the
   setup's chain. A `Reorient`, a tilted axis or a hint in a `Fixed` block returns
   `unsupported_axis_mode` from `ir::validate`; nothing is silently dropped or flattened.
   `Program::moved` carries a program into another frame (§12.1, the operation frame).
3. Arcs: `|to − center| ≈ |from − center|` within 1e-6 mm after projection onto the arc plane.
   `normal` is ±`axis` (the arc lies in the plane normal to the tool axis). The post emits G17
   when inverse kinematics maps that plane to the machine XY plane; otherwise it linearises the
   arc, or rejects it. In a `Simultaneous` block an arc is a rigid turn about the line through
   `center` along `normal`: `to.axis` is the start axis turned about `normal` by the angle the
   tip turns (whole turns and the direction do not change it; `ir::arc_turned_axis`), so an arc
   with `normal` = ±`axis` keeps its axis as in the other modes. The stored `to.axis` may differ
   from the turned one by the angle `ARC_RADIUS_TOL / r`, r being the arc's radius, and the
   chain's checks (invariant 2) compare directions by the same angle: on an arc with its
   radius, on a line (an axis along the joint's direction, two axes opposite) with the tip's
   distance from the joint's axis, the nearer end's for the pair, where a tip within
   `ARC_RADIUS_TOL` of that axis is an error on a line whose tool axis changes (D143); a line
   that keeps its tool axis turns no joint and may pass through that axis or end on it (D174,
   §12.1). Reason: an axis that far off moves a point
   at radius r by no more than the radius check accepts, while a fixed angle refused valid arcs,
   whose end points' rounding grows as their coordinates' ulp over r.
4. All numbers are finite. Feeds are > 0. A `Beam` move's power is within 0 to 1.
5. `class` is informational (preview colours, feed overrides, statistics). It never changes
   the motion.

The IR carries the *start* pose implicitly (the previous `to`). The program starts at the
setup's start pose on its clearance surface, with axis +Z.

---

## 5. Machine definition format (data, `machines/*.json`)

The field reference is `schemas/pathcraft.machine-1.json` (from `crates/job/src/machine.rs`);
`machines/generic-grbl-300x300.json` is a complete 3-axis example: axes with direction, travel,
`max_feed` and `max_accel`, the kinematic chain, feed limits (`max_cut`, `max_plunge`), the
spindle, the tool change, the controller dialect and an optional `wcs_hint`. The same router
with a 4th axis along X adds one axis and names it on the part side:

```json
{ "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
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
  and feeds in deg/min. Linear axes carry `min` and `max` in mm. Axis letters are X, Y, Z for
  linear and A, B, C for rotary axes; every axis appears once in the chain, linear ones on the
  tool side. A rotary axis may be a removable unit with a `body` (D44, §3). `controller.overrides`
  defines no keys yet, so any key is an error.
* v1 reads and validates every machine definition, rotary axes included, so a 4-axis machine
  can run 3-axis jobs. Only the LinuxCNC post writes rotary words, for an indexed rotary setup
  (M6.13, §6); `job.run` answers a rotary setup with `unsupported_axis_mode` until M6.14, and
  every other dialect refuses rotary output.
* `tool_change.procedure`: `split_files` (default) | `m6` | `m6_then_probe` | `pause_m0`.
  * **`split_files`** is the default on every controller: one file per tool, each with the full
    preamble, so no modal state leaks from one tool to the next. A tool that comes back later in
    the setup gets another file. The files are named by T number (`out.T1.nc`, `out.T2.nc`);
    when a tool has more than one file, every name starts with the file's place in the order to
    run them (`out.1.T1.nc`, `out.2.T2.nc`, `out.3.T1.nc`), and no two files of a program share
    a path (`engine::verified::file_labels`). `job.run`'s result gives each file this `name`,
    as does the oracle's report; a front end names a file by it and has no rule of its own.
    Stock GRBL 1.1 rejects M6, and it cannot jog while held by M0, so a mid-program pause is no
    clean place to touch off Z.
  * `m6` / `m6_then_probe` only when the machine definition says the controller handles M6
    (grblHAL with tool change, FluidNC with a changer, LinuxCNC, Mach, …). `pause_m0` is opt-in.
  * Each file's header comment names its tool and says to re-zero Z, and its first move after the
    preamble goes to the clearance surface. Its next motion is a rapid in X and Y there, because
    the machine can stand anywhere in XY when a file starts ([gcode.md](gcode.md) §1, "Rapids").
    A wrong physical zero is the one risk the oracle cannot see.
  * The oracle verifies a split job as one sequence on one stock model ([oracle.md](oracle.md) §1).
  See the tool-change rule in [gcode.md](gcode.md) §1.
* `laser` is optional: a machine that has a laser says how its controller is told the beam's
  power. `s_full` is the S value that commands full power, as the controller is set up (GRBL's
  `$30`); a post writes a move's power (§3 "Tool") as that fraction of it. `power_min` and
  `power_max` (defaults 0 and 1) bound the power of a burning move on this machine:
  `"laser": { "s_full": 1000 }`.
* `controller.arc_tolerance_mm` is optional: how closely the line segments the controller cuts
  an arc into follow the arc, as the controller is set up (FluidNC's `arc_tolerance_mm`). The
  cut arc may lie inside the programmed one by up to this value, which no program shows, so a
  dialect whose controller has the setting refuses a machine that does not state it (D94,
  [gcode.md](gcode.md) §2 item 14): `"controller": { "dialect": "fluidnc",
  "arc_tolerance_mm": 0.002 }`.
* `wcs_hint` is optional. When present, the oracle checks the machine envelope in absolute
  machine coordinates. When absent, it checks only the *span* of the program against the axis
  travel and says so in the report.
* The machine library is data in `machines/`, compiled into both executables as the built-in
  library. Users add their own without recompiling (§9, "Where the data comes from").

### 5.1 Kinematic chains (`pathcraft-kin`, L0)

```text
Chain { joints: [Joint], part_side, tool_side }         # each side ordered from the machine base outwards
Joint { name, dir: UnitVec3, kind: Linear { limits } | Rotary { pivot: Vec3, range }, max_feed, max_accel }
fk(chain, joints) -> Result<Pose, KinError>              # tool tip and axis in the workpiece frame
ik(chain, pose, prev: Joints, hints: [(joint, rad)]) -> Result<Joints, KinError>
part_motion(chain, joints) -> Result<Iso3, KinError>     # workpiece frame -> operation frame (§12.1)
unwrap(chain, prev, next, hints: [(joint, rad)]) -> Result<Joints, KinError>  # continuous rotaries: nearest equivalent angle
```

* By G-code convention, linear axis values are the tool's position relative to the workpiece,
  whichever side physically moves. So only rotary joints need a side in the chain.
* `ik` enumerates every solution within the joint ranges and picks one deterministically: the IR
  hints if present, otherwise the least rotary travel from `prev`, with ties broken by joint order
  and then by the smaller angle. A singular pose (tool axis parallel to a rotary axis, where the
  angle is undefined) takes the hint if one is given, else keeps the previous angle if that is a
  solution, and otherwise returns `KinError::Singular`. It never picks an arbitrary angle.
* `ik` solves the rotary angle in closed form for a chain whose only rotary joint is on the
  part side (§12.1, M6.4); on every other chain it keeps each rotary at its previous value and
  returns `NeedsRotaryMotion` when the pose's tool axis would need another value. `fk` is tested
  against hand-computed 4- and 5-axis poses, `ik` against hand-computed 4-axis poses for both
  signs of the joint's direction and `fk` round trips (`crates/kin/src/tests.rs`).
* Angles are hostile input: a joint value or hint that is NaN, infinite or more than a million
  turns from zero is an error, so turn counts are closed forms that keep their precision.
  `unwrap` moves a continuous joint to the turn nearest its hint (the hint carries the unwrapped
  angle, §12.1), else nearest `prev`, the smaller angle on a tie.
* **Conventions** (product of exponentials, each joint's screw given in the zero
  configuration). Joint values are what G-code commands: linear in mm relative to the WCS,
  rotary in radians in code (degrees in files). With every joint at 0 the tool tip is at the WCS
  origin with axis +Z, and the workpiece frame is the WCS. `Machine::chain(wcs_origin)` converts
  a machine definition: the WCS origin in machine coordinates (from `wcs_hint` or a measurement)
  moves rotary pivots and linear travel limits into WCS terms; without it linear limits are
  unknown, and a machine with rotary axes is an error. `Machine::setup_chain(workholding,
wcs_origin)` gives a setup's chain: under rotary workholding its joint turns about the WCS
origin (D63) and needs no `wcs_hint`. v1 chains have exactly three linear joints
  with independent directions.

---

## 6. Post-processor design (`pathcraft-post`, L4)

* **A single generic RS-274 writer** is configured by a `Dialect` table (data, in
  `crates/post/src/dialects/`). Each controller is one `Dialect` value; behaviour such as
  GRBL's one file per tool is a data value the generic writer implements
  (`ToolChange::SplitFiles`). No user scripting in v1: it would be a determinism and safety
  hazard.

The dialect table as designed (the struct in `crates/post/src/dialects/mod.rs` has the fields
built: the `rotary` entry, which LinuxCNC fills (M6.13); the canned-cycle entry comes with a
dialect that opts in):

```text
Dialect {
  id: "grbl-1.1" | "smoothieware" | "linuxcnc" | ...,
  units: Mm | Inch,                         # program units; IR is always mm
  decimals: { mm: 3, inch: 4, deg: 3, feed_mm: 1, feed_inch: 2, rpm: 0, seconds },
  arcs: { ijk: true, r: false, planes: [G17], max_radius, min_radius, linearize_tol: 0.002 },
  canned_cycles: { g81, g82, g83, g73 } -> bool,     # false ⇒ expand to G0/G1 (default: false everywhere; opt-in per machine)
  comments: Paren | Semicolon | None,  max_line_len: Option<usize>,
  line_numbers: Off | Every(n),  program_delims: Option<'%'>,
  preamble: [Word],   postamble: [Word],             # see below
  tool_change: M6 | M6Probe | PauseM0 | SplitFiles,
  supports: { g43: bool, g49: bool, g61: bool, g91_1: bool, unit_words: bool, m6: bool, m7: bool, m8: bool, g53: bool },
  arc_segments: Option<{ setting, min_mm, max_mm, default_mm }>,   # the controller's arc chord setting (D94)
  laser: Option<{ mode_setting: "$32=1", full_power_setting: "$30", s_decimals }>,  # None: no laser output
  rotary: Option<{ letters: [A | B | C], wrap: Continuous | Shortest | Signed,  # None: no rotary output
                   inverse_time: bool, config_note: "[AXIS_{axis}] WRAPPED_ROTARY = 0" }>,
  # never emitted by any dialect: G28, G28.1, G30, G92, G10, G41/G42, R-format arcs, N numbers
  # (semantics diverge across controllers; see gcode.md §2)
}
```

* **v1 controllers.**
  * Committed for v1.0: **GRBL 1.1**, **Smoothieware** (CNC build) and **LinuxCNC**; GRBL 1.1
    and LinuxCNC are built. Smoothieware is two dialects on one shared table (D100):
    `smoothieware`, the stock firmware, and `makera`, Makera's branch of it as the owner's
    Makera Z1 Pro runs it.
  * Conditional, chosen by the owner (D88): **FluidNC** is in v1.0, accepted on its firmware on
    the owner's ESP32 without a machine (it runs only on the ESP32, so that is the firmware users
    run); its dialect is built. **grblHAL** and **Mach3/Mach4** follow in v1.x.
  * v1.x, each a small data profile once tested on hardware: UCCNC, Centroid, MASSO, Carbide Motion.
  * Not targeted: Marlin (G0 is an alias of G1).
  * Reason: every v1 dialect needs the owner's sign-off on hardware or an official simulator (M5),
    so the list follows what can be signed off. Smoothieware's documented hazards (G28 homes, G30
    probes, G53 applies to the next line, G3 "not modal", `;`-only comments) are all avoided by the
    safe subset ([gcode.md](gcode.md) §1): PathCraft never emits G28/G30, retracts in the WCS on
    Smoothieware, repeats the motion word on every line, and uses `;` comments there.
  * The stock `smoothieware` dialect is the one exception to that sign-off (D100): the owner
    has no stock Smoothieware controller, so it is written from Smoothieware's documentation
    alone, keeps arcs off (linearised) and is marked as not accepted on hardware, in its
    files' header comment and in [gcode.md](gcode.md) §9. Reason: its users get a post, and
    nobody takes it for a tested one.
  * Before the Makera post is written, these are verified on the owner's Makera Z1 Pro and
    recorded in gcode.md: whether I/J are incremental (G91.1 is not listed), how it treats the
    unlisted preamble words G94, G40, G49 and G80 (rejected or silently ignored), which firmware
    build and `grbl_mode` it runs, and how strictly it checks arc radii. A preamble word that
    machine refuses is left out of the `makera` preamble (D100); units, plane and absolute mode are
    documented words and always written (golden rule 1). Its arcs stay linearised until the
    check shows incremental I/J and the owner has read the firmware's arc chord error from the
    machine's own configuration: the controller cuts an arc as chords within that value,
    which no program shows (as FluidNC's `arc_tolerance_mm`, D94).
* **Mandatory preamble** (golden rule 1). The writer *always* emits, in this order, before any
  motion: units (`G21`/`G20`), plane `G17`, absolute `G90`, arc mode `G91.1` where the dialect
  supports it, feed-per-minute `G94`, cancel comp `G40`, cancel canned `G80`, cancel TLO `G49`
  where supported, exact path `G61` where the dialect documents it (D29, [gcode.md](gcode.md) §1),
  WCS select (`G54`…). A post cannot turn these off. The owner decides, per controller, where
  `G94`, `G40` or `G80` is left out (`Supports`): stock Smoothieware documents neither cutter
  compensation nor canned cycles and lists neither `G40` nor `G80`, so its preamble has no
  cancel words (D102). Units, plane, absolute mode and the WCS are always written. The oracle
  independently checks that units, plane and distance mode are set explicitly before the first
  motion.
* **Postamble**: spindle off, coolant off, retract to `safe_z` with `G0` in the WCS on every
  controller (never `G28`, and no `G53` in v1), `M30` where the controller documents it as the
  program end. Stock Smoothieware documents `M30` as deleting a file from its SD card and lists
  no `M2`, so its files end after the retract with no end word (D101): a word that could delete
  a file is never written to end one. A cutting tool's file writes
  `M5` only while the spindle runs and the `G0 Z<safe_z>` only when Z is not at `safe_z` already,
  so neither appears twice; a laser file always writes both. Reason (D26): the oracle can
  verify a retract in the workpiece frame without the machine's `wcs_hint`, and a per-machine
  `G53` height could drive into a limit switch if wrong. A `G53 G0 Z<machine_safe>` after the
  WCS retract is a possible later opt-in per machine (a format change, owner decision).
* **What the writer checks.** It validates the IR, turns every pose into joint values with
  `kin::ik` on the machine's chain (the envelope is checked when `wcs_hint` gives the WCS
  origin), checks each feed as written against `max_plunge` for a pure descent along the tool
  axis and `max_cut` otherwise, and the spindle speed against its range and direction. The
  exact output (header comments, word order, only changed axis words, the motion word on every
  line) is fixed by the goldens in `tests/golden/`.
* **Feed decimals** (D25): `F` has 1 decimal in mm and 2 in inch, trailing zeros trimmed
  (`F1200`, `F333.3`). Integer feeds would round inch feeds by up to 4 % and computed feeds
  (feed modulation, inverse time) up, past limits the oracle checks exactly; so the post
  rounds to nearest and checks the rounded feed against the machine limit before writing it.
  An inverse-time `F` (`G93`, M7) has `decimals.feed_inverse` places, 3 (D67, §12.1).
* **Number formatting**: a single function `fmt_fixed(x, decimals)` built on Rust's `core::fmt`,
  which formats exactly and the same on every platform. Negative zero becomes `0`.
  Trailing zeros are trimmed per dialect.
* **Exactness after rounding** (`post::arc`): an arc is written as pieces of at most 90°
  (never a full circle, never a P word), each starting where the controller is (the rounded
  previous end), with a rounded centre whose written path stays within `WALL_MARGIN` of the IR's
  circle and whose written radii agree within 0.001 mm (gcode.md §1), so an arc moves the path no
  further than rounding moves a line; otherwise the piece is split and finally written as
  chords. Arcs with r < 0.05 mm or r > 5 m are chords (gcode.md §1). The arc's axis-aligned
  extreme points are checked against the travel.
* **Arc output.** G2/G3 only in the G17 plane, with incremental I/J (G91.1 where the dialect
  supports it). A dialect enables arcs only once its arc semantics are verified: on for GRBL 1.1 and
  LinuxCNC; off (linearised) for `smoothieware`, which has no hardware check (D100), for `makera`
  until its hardware check confirms incremental I/J and the arc chord error is known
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
* **Laser output** (dialects with `laser`). Laser work is a file of its own per laser
  (`PostedFile::laser`), since the controller runs it in its laser mode: the header names the
  settings it needs, `M4 S0` arms (dynamic power; constant power, M3, is `unsupported`), each
  burning move carries `S` = power × the machine's `laser.s_full` on its line, `S0` precedes
  every rapid, `M5` disarms, and there are no spindle start, coolant or tool-change words. A
  burning power outside the machine's range is `power_limit`; rounding to the S grid never
  leaves the range, and a burning power whose S rounds to 0 is an error. The rules and their
  sources: [gcode.md](gcode.md) §1 "Laser".
* **Drill cycles and pauses.** No strategy produces `Item::Cycle` (drilling is written as plain
  moves, §3) and canned cycles are off on every dialect; a cycle or a pause the post cannot
  write returns `unsupported`. Nothing is dropped.
* **Rotary output** (M6; the design). Per block: inverse kinematics (§5.1), then
  unwrapping, then joint-space subdivision to `linearize_tol`, then feed conversion (inverse time
  where the dialect supports it, otherwise an error), then words. Rotary joints move only on the
  clearance surface unless the block is `Simultaneous`. Built (M6.13): on a dialect with a
  verified `rotary` entry (LinuxCNC), a rotary setup's file sets the joint's angle in a `G0` of
  its own right after its retract, and a `Reorient` is a `G0` with the rotary word alone, both at
  or above the clearance height (`crates/post/src/lib.rs`); outside a `Simultaneous` block any
  other move that turns a rotary joint is `unsupported_axis_mode`, and a dialect without the
  entry is `unsupported`. Built (M7.10): in a `Simultaneous` block a move that turns the joint
  is written in parts with the unwrapped rotary word (§12.1; `crates/post/src/simultaneous.rs`),
  a rapid's parts as `G0`s that turn the joint only with Z at or above the clearance height and
  move no Z while it turns. Built (M7.11): a feed move that turns it is written in inverse time
  (§12.1, "Feed"; `crates/post/src/inverse.rs`) on a dialect whose `rotary.inverse_time` is
  on, and is `unsupported` on any other. It is on for no dialect until M7.2 has checked
  LinuxCNC's `G93` in its simulator.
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

* It follows RS274NGC (Kramer, Proctor, Messina, NIST IR 6556, 2000): a lexer that rejects
  NaN or garbage numbers, duplicate words and two words of one modal group in a block, and a
  modal state machine over the RS274NGC modal groups. Its output is a stream of **canonical
  events in joint space**: X/Y/Z in absolute WCS millimetres plus A/B/C in degrees for the rotary
  axes the machine has, each event with its source line and column. Turning joints into tool poses
  is the oracle's job ([oracle.md](oracle.md) §2), not the parser's.
* Rotary words and inverse-time feed (`G93`) are parsed in v1. How a controller wraps rotary
  angles is a dialect option. An arc block that also moves a rotary axis is an error.
* Canned cycles G81/G82/G83/G73 are to be expanded into canonical rapids and feeds, so the
  simulator sees exactly what the controller will do (R plane, G98/G99), once a dialect opts in
  to canned-cycle output; until then they are rejected (`E-UNSUPPORTED`).
* **Unsupported means an error, not a skip**: G41/G42 and G41.1/G42.1 (PathCraft never emits
  them; with them the controller offsets the path by a radius only it knows, so the oracle could
  not verify what is cut), G68 rotation, G51 scaling, macros, `O` subroutines, and parameters `#`
  are rejected with a location. The oracle cannot verify what it cannot interpret. So is
  anything whose result would be controller state: a WCS change after motion, G43 tool length
  offsets (except `G43 Hn` for the loaded tool on a machine with a tool table, gcode.md §2
  item 9), G10 and G92 offsets, G38.x probing, M48/M49, and motion after a G28/G30 move (G28/G30
  themselves are a warning the oracle blocks on, oracle.md §2).
* The dialect is a parser option (`Profile`), because some semantics differ (e.g. GRBL's arc
  radius tolerance, or whether M6 is an error). The default is strict RS274NGC
  (`Profile::rs274ngc`); the oracle reads each program with its dialect's strict profile, and
  `Profile::lenient` is for preview and hand edits, never for verification. Every input-sized quantity is capped (`Limits`).

The interface (`gcode::read`, `gcode::Reader` (`next_line`, one line at a time, forward only), `gcode::lex`, `Profile`, `Machine`, `Limits`, the events) is
documented in `crates/gcode/src/`. The detailed parser specification (lexical layer, modal
groups, per-line semantics, the diagnostics catalogue and the round-trip requirement) is in
[gcode.md](gcode.md) §3–7.

---

## 8. Oracle (`oracle/`, crate `pathcraft-oracle`) **[ORACLE]**

The oracle judges programs; it never generates them. It replays the emitted G-code text against
part and stock and must pass every program before it is written out. Its design priorities, in
order: **independent, simple, correct, then fast.** Each finding is `block` (safety: the program
fails and no file is written), `warn` (quality: the file is written, the warning stays visible) or
`metric` (a number the corpus floors compare). The full design (inputs, pipeline, severities,
tolerances, analytic tests, reference corpus) is in [oracle.md](oracle.md), which belongs to the owner.

It is implemented: `verify` and `verify_sequence` (a split job on one stock model), strict
reading, static checks,
the closed-mesh check, the heightmap with the sweep (closed form for flat cutters,
golden-section search for ball and bull-nose) and its order-dependent checks
(rapid contact and clearance, shank, ramp angle, cutting with the spindle off), arcs and helices
as chords within `cell/20` that the safety checks treat conservatively, exact contact checks
against `KeepOut` fixtures, the exact part check, the comparison with part + allowance and the
achievable surface of the program's tools, the measured scallop for ball and bull-nose
programs, the radial engagement of the cutting moves per operation the caller names
(`verify_operations`, M4.1), and the JSON report; beside them the laser checks (`verify_laser`),
the thread region (`verify_threads`), the tri-dexel stock, keep-down rapids, the tool holder
and shank (`holder_contact`; table setups M6.21, rotary setups M6.9), and on a rotary setup the
rapids against the clearance cylinder and the cuts, part and fixture checks and the comparison
on the tri-dexel stock (M6.8–M6.10). A rotary joint turning in a feed move, a tool axis that
turns during a move and keep-down rapids on a rotary setup are `block` findings
(`unsupported_axis_mode`): M7 is the open work, and [oracle.md](oracle.md) §2 names each case.

---

## 9. Command registry (`pathcraft-engine`, L5)

Every capability is a registry command: one registry serves the desktop UI, the CLI, the MCP
server and the desktop app's control channel. A command is a type implementing `Command`
(`crates/engine/src/lib.rs`):

```rust
pub trait Command {
    const ID: &'static str;                 // "job.run", "gcode.verify", ...
    type Params: DeserializeOwned + JsonSchema;
    type Output: Serialize + JsonSchema;
    fn docs() -> CommandDocs;               // summary, markdown body, read_only, examples
    fn run(ctx: &mut Ctx, p: Self::Params) -> Result<Output<Self::Output>, CommandError>;
}
pub struct Output<T> { pub value: T, pub diagnostics: Vec<Diagnostic> }   // warnings never vanish
pub struct Diagnostic { severity, code, message, location: Option<Location> }
pub enum Location { Param { pointer }, File { path, pointer | line, column }, Op { op_id },
                    Point { at }, GcodeLine { line }, Job { pointer },    // Job: into the session's open job
                    Curves { part, curves, at } }        // curves of a drawing, and a point on them
```

The commands of a build, each with its docs, params schema and output schema, are
`schemas/commands.json` (a snapshot test keeps it current) and `command.list` /
`command.describe` at run time; each command's `docs()` is its reference. New commands go in
`crates/engine/src/commands/<area>.rs`, registered in `commands::register`.

**The docs site.** `cargo xtask site` generates static HTML from the repository alone: a page per
command of `schemas/commands.json`, per data file schema in `schemas/`, per machine file in
`machines/`, per dialect of `pathcraft_post::dialects::all()` (its facts from the `Dialect`
value, its notes from the defining module's `//!` docs) and per Markdown doc. Nothing on it is
written by hand twice: a command's page is its `docs()` and schemas, so the reference cannot
drift from the build. The generator is xtask's own code with `pulldown-cmark` for Markdown (a
static site tool would be a second toolchain, with a theme and fonts to audit, rule 8). The
`site --check` gate of `cargo xtask ci` requires every internal link and anchor to resolve, a
page for every command, format, machine, dialect and doc, and no empty page; external links are
not fetched. The same inputs give the same bytes. CI builds the site on Linux x86_64 and keeps
it as the run's `docs-site` artifact; it is published nowhere yet (docs/roadmap.md, "Open").

**The user guide** is the Markdown of [docs/guide/](guide/README.md), a section of the site
(M5.34). It is the one place that tells a user how to work with the program, and two things
keep it from drifting. Its command lines are run: the test `every_command_line_of_the_guide_runs`
(`apps/pathcraft-cli/tests/user_guide.rs`) writes each page's files into an empty directory,
runs every `pathcraft-cli` line of its `sh` blocks with the built binary as a fresh
installation would, and holds each `json output` block against the answer; a `pathcraft-cli`
line outside a block that runs is refused. And a control of the app is written in emphasis
(`*Calculate all*`), which `every_app_label_of_the_guide_is_in_the_app` requires to be a label
in the app's sources. Its jobs name their parts in the built-in examples (`builtin:examples/…`),
so a reader runs them without any file but the one shown. A workflow gets its page with its
operation, never before.

* **One path in.** The `Registry` erases types to `invoke(id, serde_json::Value) ->
  Result<Value, CommandError>`. **UI, CLI, MCP and the control channel all go through
  `invoke`**; the UI dispatches by id through the shell's `Dispatch` trait
  (`crates/ui-egui/src/lib.rs`), so it has no path to the engine that the CLI and MCP lack, and
  no action is UI-only. Tests assert that every CLI subcommand maps to a registry id
  (`every_subcommand_maps_to_a_registry_id`) and that every id is an MCP tool
  (`tool_names_round_trip_for_every_registry_id`); `call` in the CLI reaches any id.
* **Examples are tests.** `docs().examples` (params, optional `before` calls in the same session,
  and the expected output or error code) run in `cargo test -p pathcraft-engine`.
* **The envelope.** `invoke` returns `{ "value": …, "diagnostics": [ … ] }`; a failure is a
  `CommandError { code, message, location, diagnostics }` that carries every problem found (all
  validation errors of a job, for example). Job and part problems point into the file (`File`
  with a JSON pointer, or line and column for syntax errors) or, for an inline job, into the
  params (`/job/…`). A code keeps one meaning wherever it is raised.
* **I/O through the host.** `Ctx` holds a `Session` (the job open for editing with its history,
  imported parts, the last generated programs, the oracle's judged programs and the caches of
  "Reuse" below), the running command's cancellation token ("Cancellation" below) and a `Host`
  trait for I/O (`read(path) -> bytes`, `write(path, bytes)`, atomic), provided by the front
  end. This keeps the engine free of `std::fs` (§11). MCP gets undo for free.
* **Job sources.** A command that reads a job takes `path`, an inline `job`, or
  `session: true` for the job open in the session with its unsaved edits (part paths relative to
  its file).
* **Determinism.** Same inputs, same output bytes (§10), images included. A result that would
  exceed a size limit (segments, cells, stocks) is an error naming the limit, never a shortened
  result.
* **Versioning.** Ids are stable. A breaking change to a command's params needs a versioned
  command that keeps the old one available for a release (the trait has no version yet; no
  command has needed one).

**The pipeline** (`job.run`, `crates/engine/src/pipeline.rs`): generate (strategy, linking,
`ir::validate`), post for the machine's controller dialect, then the oracle on the posted text,
every file of a split job as one sequence on one stock, with the owner's tolerances. Any `block`
finding fails the command with `verification_failed` and every finding as a diagnostic, and no
file is written; files are written only after every file of the setup has passed, and only from
a `Verified` (§13). The result's `ops` (the post's line map) names the operation behind each
line, so a front end can name the operation of a finding. The oracle gets the same runs as its
operations (`verify_operations`, oracle.md §1): one span per run, named by the operation's id,
with the engagement target where the operation's kind declares one (`pipeline::op_spans`:
`adaptive`, and `zlevel` with `adaptive` passes). So every report the engine
returns (`job.run`, `sim.render_png`, `gcode.verify`, the Verify tab) has the `engagement`
section: each operation's largest radial engagement and where (oracle.md §2 step 3c), and
`engagement_over_target` where an operation passes its target. `gcode.verify` builds the same
oracle inputs for files given by path; it names their operations only when the files are the
program the job posts for the setup, byte for byte (it generates and posts the job to compare),
and otherwise reports the whole program's engagement with the info `lines_not_attributed`. A
failed verification is a result (`pass: false`), not a command error.

**Cancellation** (M2e.9, `geom::cancel`). `Ctx::cancel` holds the running command's token, which
a front end may set from another thread. The engine checks it between parts, operations and the
pipeline's stages, the strategies inside their long loops (through their `Context`) and the STEP
import while it tessellates; once it is set the command returns `cancelled`. The oracle shares no
code with the generators (D33) but takes the same token in its verification, stock snapshots and
playback (oracle.md §2 step 3, "Cancellation"), so a cancel stops a verification too; a cancelled
verification is never a report, so it is never a pass, writes nothing and is not kept. Every
check comes before the command changes the session or writes a file, so a cancelled command has
changed nothing and written nothing (a simulation `sim.stock` or `sim.advance` made for the call
goes with the cancel). The exceptions are the caches of parts, plans and judged runs (see
"Reuse"): a part imported, an operation planned and a run the oracle judged to its end before the
cancel stay cached, which changes no result, and the command that follows needs not do them
again; a plan or verification the cancel interrupted is never kept. Playback's player, which a
cancel may stop between two steps, starts again from step 0. Checking a token changes no result
(§10). Only the desktop app's worker sets one (the CLI and MCP do not).

**Progress** (M2l.3, `engine::progress`). `Ctx::progress` is where the running command reports
the pipeline's stage (planning or linking operation k of n, the post, the verification) and the
operations whose plans came from the plan cache; the desktop app's worker hands each long command
a fresh one with its token and the shell reads it through `Dispatch::progress`. The engine only
writes it, so a report changes no result (§10).

**Cycle time** (`engine::cycle_time`, M4.10). `job.run` and `gcode.verify` return `cycle_time`
beside the report, never in it (the report is the oracle's): the program's estimated run time
on the job's machine from the canonical motions the oracle's reader gives, per-axis
`max_feed`/`max_accel`, trapezoidal profiles and corner speeds, in total, per kind of motion
and per operation. Its sources, its model and its assumptions (rapids, corners, tool changes)
are the module's docs. It judges nothing; when a program cannot be estimated (a feed that turns
a rotary axis outside inverse time, G28), the field is absent and a warning says why. `sim.stock` times each segment of the path by
the same model, so playback runs in machine time; without an estimate it uses each move's length
over its feed, rapids at the machine's `rapid_estimate` (the info `playback_by_feed`).

**Reuse** (`engine::reuse`, `engine::parts_cache`, M2e.11). The session keeps the last judged
run (program, posted files, the oracle's `Judged` with its report and final stock) per job source
and setup, keyed by everything the run depends on: the job as parsed, its source, the setup, the
machine it resolves to, and the part files, which are read and hashed again on every lookup and
must still have the `sha256` the job states. `job.run` (Calculate and Export alike),
`sim.render_png` of a setup's own program and `sim.stock`/`sim.advance` without a simulation take
that run when the key is the same, instead of running the pipeline again. The invariant: **a
reused result is the judged one for an identical key**, byte for byte what a fresh run returns
and writes (the pipeline is deterministic, §10); reuse never makes a `Judged`, files are written
only from its `Verified`, a run that ended in an error is never kept, and any change to what the
key covers runs the pipeline. Imported parts are kept the same way, by resolved path, file
content hash, format, units and transform, bounded in count and bytes; a file that does not
import is never kept. When the run itself is new, each operation's strategy plan is kept too
(`engine::plan_cache`, M2e.13), keyed by everything its strategy reads: the operation's kind,
every field of the context the pipeline resolves for it (a new `Context` field does not compile
until the key covers it), its part as the job states it (file hash, format, units, transform)
and, for an operation that reads the in-process material, the keys of the enabled operations
before it. The machine, feeds and the rest of linking are not, since no strategy reads them, with
one exception: adaptive Z-level weighs its moves at the feed the machine runs them
(`Context::feed_cap`, the machine's `max_cut` over the cut feed), which the pipeline sets, and the
key covers, for that operation alone (`strategy::reads_feed_cap`); a feed or machine edit plans
it again and no other operation. So an edit plans again only the operations it reaches, while linking, the post and the oracle run
on the whole program (golden rule 1); a plan is the one a fresh planning gives (§10), an error
or an interrupted plan is never kept, and the cache is bounded in count and bytes. The caches
belong to the session: the reset after an `internal_panic` (`session_reset`, §13) clears them.

**Looking is not verifying.** `sim.render_png`, `view.scene`, `op.region`, `sim.stock` and
`sim.advance` only show (programs, failing ones included, or an operation's area) and write no G-code:

* `sim.render_png` draws the oracle's final heightmap, with the thread region's tri-dexel column
  tops in place of its cells where the oracle judged a thread mill (`region_unsupported` where it
  cannot), and on a rotary setup the tops of its tri-dexel stock's Z rays (read only; the engine simulates nothing itself) as a PNG whose bytes depend only on the inputs (`commands/render.rs`).
* `view.scene` is what the 3D view draws, so the UI gets it the way the CLI and MCP would: parts,
  stock and the program the last `toolpath.generate` or `job.run` left in the session, in the
  workpiece frame, each point with tip and tool axis (rule 7), each segment with its move class
  and, for a posted program, its G-code line (`engine::preview`). It regenerates nothing. The
  preview is only for looking: the oracle judges the posted program, never this.
* `op.region` is the area an operation would cut, seen along its tool axis (a pocket's cleared
  area, a profile's band on its side, drilling's holes), from the strategies' own regions
  (`strategy::area`) with the operation as given in place; the 3D view shades it while the
  operation's geometry is chosen. A wrapped operation's area is on its unrolled plane, with the
  cylinder that lays it on the part (D145). It plans nothing.
* `sim.stock` is simulation playback from the oracle's stock model, never from the preview: the
  stock after the first k steps of the program the oracle judged is the oracle's own
  (`stock_snapshots`; oracle.md §2 step 3, "Snapshots"), with the path as the oracle reads it
  (`engine::sim`). `sim.advance` gives the same stocks step by step: the session keeps the
  oracle's resumable stock (`StockPlayer`, oracle.md §2 step 3, "Playback") per playback with
  keyframes within a memory budget to go back from, and returns only the cells changed from the
  stock the caller has; its result depends only on its params (`engine::play`). Where the
  oracle judged a thread mill on the thread region's tri-dexel columns (D92), both also return
  those columns (`region`: each column's material intervals over its cell, from
  `region_snapshots` and `StockPlayer::region`), and a front end draws them in place of the grid
  over their cells as `engine::sim_region`'s mesh, the one its test compares with the oracle's
  stock. The commands return columns, not the mesh: a thread's mesh is millions of triangles,
  its columns a few megabytes. A rotary setup plays back its tri-dexel stock, the stock it is
  judged on (D68): its Z rays come as that `region` (`tri_dexel_snapshots`,
  `StockPlayer::tri_dexel`), and the path carries the rotary joint's angle at each point, by
  which a front end turns the scene so the part turns as the program turns it
  (`engine::sim_rotary`). The engine simulates nothing itself.

**Editing** (`engine::edit`, `commands/edit.rs`). The session holds at most one job open for
editing, with its undo and redo stacks (`job.new`, `job.open`, `job.close`, `job.get`,
`job.save`). Opening, creating or closing a job over unsaved edits is `unsaved_changes` unless
`discard: true`. Edits are
`job.edit` (a JSON Patch, RFC 6902, so every field is editable with one general command),
`op.add`, `op.update` (a JSON Merge Patch, RFC 7396, of one operation by its stable id),
`op.remove`, `op.move`, `job.rename`, `job.nest` (a setup's instances packed onto its stock,
"Nesting" in §3), `part.transform` (a part's transform changed by steps,
move, turn, mirror, scale and lay flat, in the job frame or a setup's workpiece frame; exact at
quarter turns and axis mirrors, its moved column on the placement grid), `part.replace` (a part
pointed at a moved or a revised file, keeping what refers to it; D169, "Face selections" in §3),
`job.undo` and `job.redo`. An item's id is its one name,
unique per kind (operations across the job) and 1 to 64 of the POSIX portable file name
characters (A-Z a-z 0-9 - _ .), since a setup's id is part of an export's suggested file name:
`job.rename` changes it together with every field that names the item, which the job
model knows (`Job::references`, offered as `job.references`), so a front end can put a rename into
the same `job.edit` as other changes, one undo step.

Each edit is one undo step. The candidate job goes through the job model's own parser and
validator (`Job::from_json`), so only a valid job is ever accepted: a rejected edit returns every
problem and leaves the job and both stacks unchanged. Undo returns the job byte for byte; the
history is bounded (`edit::MAX_HISTORY`). An edit replaces the open job only after it has fully
succeeded, so a panic cannot leave it half-changed (§13). The edit commands change only the
session, so MCP marks them `readOnlyHint`, except `job.nest`, which writes a file when given an
`output`.

**Explanations** (`engine::explain`). One table gives every code a command can report, from
every layer, a title, what it means and what to do, in plain language for people who run CNC
machines. It is in the engine, the lowest crate every front end uses, so the CLI and MCP can
show the same text as the desktop UI. The test `every_code_has_an_explanation` fails for a code
defined in the source without an entry, and for an entry whose code is gone.

Part hashes use an in-crate SHA-256 (FIPS 180-4), so hashing adds no dependency.

**CLI** (`apps/pathcraft-cli/src/main.rs`; its usage text lists the subcommands). Each
friendly subcommand is one registry id (`SUBCOMMANDS`), `call <id>` reaches any id, and `mcp`
starts the MCP server. `call <id> --job <file> -o <file>` runs a command of the editing session
(`part.transform`, `op.update`, `job.edit`, …) on a job file: `job.open`, the command,
`job.save` to the output, which may be the job file itself; a step that fails writes nothing
(M2m.12). `call job.new <params> -o <file>` writes a new job the same way, without a job to open
(M2n.9). Output is JSON on stdout (`{"ok": true, "value", "diagnostics"}`, with `saved`, the
result of `job.save`, after a session call; or `{"ok": false, "error"}`); exit codes 0 success,
1 the command failed or a verification did not pass, 2 bad usage.

**Where the data comes from** (M5.28; `pathcraft_mcp::library`, its tests). The executables run
from any directory: the built-in machine library (`machines/*.json`) and examples (every corpus
job with its part files) are compiled into both (`crates/mcp/build.rs`), and reading them needs
no file. A built-in file's path starts with `builtin:` (`builtin:machines/<file>`,
`builtin:examples/<name>/job.json`); every front end's `Host` serves these from the binary,
read-only, before its own rules (`WithBuiltins`), so a job's relative part paths resolve inside
the example. A machine id is looked up in this order, the first that has it winning:

1. the explicit library: `--machines <dir>`, else `$PATHCRAFT_MACHINES` (for development);
2. the user's own machines: `machines/*.json` in the configuration directory
   (`$PATHCRAFT_CONFIG_DIR`, else the platform's: `pathcraft` under `$XDG_CONFIG_HOME` or
   `~/.config`, `~/Library/Application Support` or `%APPDATA%`), where the tool
   libraries (`tool-libraries/`, read by every front end) and the desktop app's settings are
   kept (§9.1);
3. the built-in library.

`machine.list` names each machine's `source` and the files of the same id it `shadows`. A file
that cannot be read or is no valid machine is a warning naming it (the CLI's stderr, the app's
start-up notices), and every other machine, the built-ins among them, still loads. The examples
are the job directories of `$PATHCRAFT_EXAMPLES` when it is set, else the built-in ones. Nothing
is looked up in the current directory.

**MCP** (`pathcraft-mcp`, run as `pathcraft-cli [--machines <dir>] mcp [--root <dir>]...`;
protocol details in `crates/mcp/src/lib.rs`). Each registry command is one MCP tool (`.` → `_`,
so `job.validate` is `job_validate`), with the params schema as `inputSchema` and the docs as
`description`; `Server::new` refuses to start if two ids map to the same tool name.

* **The docs are what an agent reads** (M5.35). A command's docs are complete or the build's
  tests fail (`commands::meta::doc_problems`, test `every_command_is_fully_documented`): a
  summary, a body that says when to call the command, what it returns and what to do about each
  error, at least one example, every error code an example shows named in the summary or body,
  and a description for every parameter. The tool description is the summary and the body,
  then where the examples are (`command_describe`, since `tools/list` has no place for them).
  [agent-tutorial.md](agent-tutorial.md) takes an agent from a part to a verified program; its
  request blocks are replayed against the built server and its response blocks checked
  (`apps/pathcraft-cli/tests/agent_tutorial.rs`), so the page cannot drift from the server.

* **Transport: stdio only**, started by the agent host as a local subprocess: one JSON-RPC 2.0
  message per line on stdin and stdout, nothing else on stdout. There is no network listener,
  so there is nothing to authenticate. A remote transport (streamable HTTP) needs its own
  authentication design and is a separate decision.
* Malformed messages get a JSON-RPC error and the server keeps reading; a line longer than
  16 MiB is discarded with an error, so input never sizes an allocation beyond that.
* `tools/call` goes through `Registry::invoke` inside the same last-resort guard as the CLI
  (`pathcraft_mcp::invoke_guarded`). A command error is the `CommandError` JSON with
  `isError: true`, so an agent sees the same codes and locations as a CLI user. After an
  `internal_panic` the session is cleared (`session_reset`), except the open job and its
  history (§13).
* **File access** is confined to the workspace roots given with `--root` (`RootedHost`). Paths
  are resolved (symlinks, `..`) before the root check: a read canonicalises the file, a write
  canonicalises the parent directory and writes the file name inside it (atomically; a write
  over a symlink replaces the link, never its target). A relative path is taken relative to the
  first root, never to the current directory. Without a root, every file read and write is
  refused. The machine library and the tool libraries are loaded at start ("Where the data comes
  from"), not through the roots; the built-in examples (`builtin:…`) are readable without a root, never writable.
* Commands whose docs are not `read_only` (they write files: `job.save`, `job.run` with an
  output, `job.nest` with an output, `sim.render_png` with an output, `tools.save`, `tools.sync` with an
  output) carry MCP's
  `destructiveHint`, the others `readOnlyHint`, so hosts can ask the user before a write. Every
  tool carries `openWorldHint: false`.
* **No machine control.** The registry has no command that talks to a machine (§1), so neither
  the MCP server nor the control channel can move one.
* **Implementation:** a hand-rolled, synchronous stdio JSON-RPC loop with no dependency beyond
  the engine, the job model, `serde_json` and `miniz_oxide` (which inflates the built-in machine
  library and examples). The official SDK `rmcp`'s stdio transport enables tokio's `net`
  feature, which `deny.toml` bans (§13), and the SDK pulls tokio, futures, tracing, uuid and
  chrono for four methods; adopting it later only replaces `serve` behind the same `Server`.

**Control channel** ([control-protocol.md](control-protocol.md)). The desktop app's local
channel lets an agent run a registry command as if the user had clicked it (`command.run`,
through the shell's `Dispatch`, between UI actions), read what the UI shows and take a
screenshot. It is off unless `--control` is given, listens on 127.0.0.1 only and requires a
token first (§13).

### 9.1 Desktop UI (`pathcraft-ui-egui`, L6)

The workflow is the familiar one (setups, operations, a tool library, simulate and verify), so users
of other CAM programs find their way. The visual design, layout, icons and naming are PathCraft's
own; no other program's assets or layouts are copied (AGENTS.md rule 8). The audience is people who
run CNC machines: easy to understand, but not a beginner's wizard. What each button, field and row
does is in the `//!` docs of `crates/ui-egui/src/<module>.rs` and the tests named below.

**A thin shell.** `apps/pathcraft` opens an eframe window on wgpu and hands each frame to
`pathcraft_ui_egui::Shell`. The shell reaches the engine only through a `Dispatch` (`invoke(id,
params)`) the front end supplies; the app's runs the registry inside `pathcraft_mcp::invoke_guarded`
(§13) on the engine's thread (below), followed by `reset_after_panic` as in the MCP server, so an
escaped panic is an `internal_panic` error and never writes G-code. A window-system panic at start-up (a missing system
library) ends the app with an error message. The shell keeps no job model: after every command that
may change the job it reads it again (`job.get`) with the 3D view's scene (`view.scene`, `session:
true`) and which operations the next calculation plans again (`toolpath.plans`), and shows only
that. It has no file system, thread or socket of its own: the front end
supplies a `Host` (the app's `DesktopHost` takes absolute paths only and writes atomically, because
a desktop app's working directory is wherever its launcher started it) and the traits `FileDialog`,
`Settings` and `FileManager` (`files.rs`), an `AutosaveStore` (`autosave.rs`, the autosave folder
and its thread), and optionally a `WorkClock` (`lib.rs`) that bounds
playback's work per frame; without one, the buttons that need it are disabled with the reason, and
without a `WorkClock` one `sim.advance` call reaches the step. A long command (`busy::LONG`:
`job.run`, `job.nest`, `sim.render_png`, `sim.stock`, `part.import`, `part.replace`, `view.scene`) goes
through
`Dispatch::start` and `poll`; the app's dispatcher is a worker thread that owns the engine and runs
every command in order (M2e.8), and the defaults run it at once, with the same result. While one
runs the shell invokes nothing: frames keep drawing, every action that would run a command is
disabled with the reason, the job tree is greyed under an overlay with *Cancel*, and the control
channel's commands wait (`busy.rs`). *Cancel* sets the command's token (`Dispatch::cancel`, §9
"Cancellation"); the shell applies the `cancelled` that follows as a change of nothing, and a
cancel after the result is in leaves the result as it is.

**Every action is a registry command.** `actions.rs` is the table: `ACTIONS`, `ROWS`, `DROPS` and
`GESTURES` (a drag or a key without a button) give each action's label and the registry ids it runs
(with `on_failure` after `verification_failed`). Everything else is classified too: `OPENERS` (open
an editor, a prompt or a mode, with the action that applies it), `PLAYBACK`, `READS` (`job.get`, `view.scene`, `toolpath.plans`), `ON_LEAVE` (`job.validate`), `REFERENCES`
(`job.references` when an item's name changes), `FOLLOW` (`sim.advance` for a playback's stock),
`CUT_REGION` (`op.region` while an operation's geometry is chosen), `REFRESH` (`tools.sync` after a
job is opened or a library changes), `START`, `VIEW_CUBE` (the view
cube's faces, edges and corners), and the host-local
actions in `LOCAL` and `LOCAL_PREFIXES`. A local action changes only what is shown or held in a form
(selection, the job tree's rows and placeholders, the camera, masks, filters, panels, preferences,
Cancel, Acknowledge, copy), or asks the desktop for something outside the registry (*Show folder*
through `FileManager`, like the file dialog); it never changes the job or writes a file other than
the app's own settings (below, "Files and dialogs"). Each command the shell runs is logged in the
Commands tab as `pathcraft-cli call <id> '<params>'` and as MCP `tools/call` params, copyable; that
tab and the command lines in tooltips are part of the design (D60). A run of the calls playback makes each frame
(`COLLAPSED`: `sim.advance`) is one entry with its count and the last call, which gives the same
result alone. The one command run unlogged is the control channel's `ui.state` reading the job
(`job.get`, which changes nothing).

**The action test.** `every_ui_action_maps_to_a_registry_id` (`action_tests.rs`) works every action
of the table under a recording `Dispatch`, with a failing calculation, a playback and every kind of
job tree node: each action runs exactly the commands the table names (besides `READS`, `ON_LEAVE`,
`REFERENCES`, `CUT_REGION`, `FOLLOW`, `REFRESH` and the part inspector's `part.pose`); every id is in `command.list`; every button shown is in one of the lists, so a new
button must be classified; and replaying the log in a fresh engine returns every result again (jobs,
programs, reports, stocks, errors) and writes the same files, so nothing the UI does is UI-only.
`apps/pathcraft-cli/tests/ui_script.rs` builds, calculates, exports and saves the corpus 07 pocket
job through the UI; `pathcraft-cli run` on the corpus job and on the saved file writes the same
bytes, which are the corpus golden.

**Layout** (D42). A **ribbon** in tabs (Job, Geometry, Toolpaths); the **job tree** on the left;
the **3D view** in the middle, with the **program bar** at the foot of its column; the
**inspector** on the right; the **bottom panel** (Verify, G-code, Commands, Messages); a one-line
**status bar**. Panels collapse (`panels.rs`, D55): the bottom panel to its tab row, with no
separate results bar, opening by itself only on a blocking finding of the active setup (Verify) or a
new error (Messages); the side panels to a strip. Collapsed states and dragged sizes persist as
`ui.json` (`pathcraft.ui/1`) in the settings store. Lengths are shown and typed in the display units
of the preferences (mm or inches, `prefs.rs`, `pathcraft.prefs/1` beside `ui.json`).

**One role per area** (D62). Each area of the window has one role, and what its role leaves out is
shown or done in the area whose role it is:

| Area | Shows | Does |
|------|-------|------|
| Ribbon | tools, never the job's state | creates, opens files, windows and dialogs |
| Job tree | the job's elements, each with its state | structure only: selects, folds, deletes, reorders, switches on and off |
| Inspector | the selected element and its entry in the user's tool library, nothing of the job as a whole | changes the selected element |
| Status bar | the job-wide context and state | nothing |
| 3D view | the job's geometry, the active setup's program, and in its empty state why the canvas shows what it shows | selects by picking, plays a program back |
| Program bar | the selected setup's program: its state | calculates, simulates, exports it |
| Bottom panel | the active setup's reports (Verify, G-code) and the app's log (Commands, Messages) | goes where a line points |

Each fact has one home. An element's state is on its row in the job tree, which is always in view
(a status as a badge on the row's icon, its words in the tooltip and the accessible value); an
operation's inspector repeats neither its status nor its *In program* switch; the job-wide state is
in the status bar; the selected setup's program's state, and why its export is locked, are in the
program bar too, beside the actions that change them; nothing
is shown twice beyond that but the 3D view's empty state, which says why the canvas shows what it
shows (no part, no stock, no operation, a failed calculation), since that is where the user looks
for the toolpath; that a program is not calculated, out of date or failing verification is the
program bar's to say, right below the canvas. Each action has one **home**, the area its kind belongs to
by the table, with its button there, and may be reached by the **secondary routes**, which are the
same for every action: its key; the context menu (a right click) of what it acts on or creates in,
on a tree row or in the 3D view, which offers the actions of that thing's homes; the 3D view's empty
state (`empty_state.rs`, a card on an empty canvas, a strip along its foot over a scene), whose one
button is the next step or opens the tab that says what went wrong; and what points somewhere (a
pick, a message's *Locate*), which selects. A secondary route runs the home button's code under its
name (the empty state's button says the step in its own words: *Import the part…*, *Choose the stock
and origin*), and no action is only on a secondary route. Why: a state shown in several places in
slightly different words, and actions reachable from areas that disagree on what they are for, make
a window hard to learn and its areas hard to tell apart. The context menus (`context_menu.rs`) hold
only actions with a home button, under its name (`context_menu_tests.rs`); after every step of a
walkthrough over every kind of node, the button of each action placed in the ribbon or the job tree
(`actions::home`) stands in its home and the status bar holds none (`area_tests.rs`). Playing a
program back is the 3D view's, but *Simulate*, which opens it, is the program bar's button, so the
ribbon has no Simulation tab.

**The program bar** (`program_bar.rs`, M2g.10) is one fixed-height row at the foot of the 3D view's
column, between the canvas (and its playback bar) and the bottom panel, shown while the job has a
setup. It is for the selected setup's program: on the left its name and its state in the job
tree's words (the verdict a link to the Verify tab, a failed calculation one to the Messages tab;
neither runs a command), on the right only the actions that state allows: *Calculate* while it is
not calculated, out of date or to verify (*Calculate all* with one setup, *Calculate setup* with
two or more, and then *Calculate all* beside every state's buttons), *Simulate* and *Export
G-code…* once it is judged (*Export G-code…* disabled with the lock while verification failed,
and offered too while it is out of date, where it asks to recalculate first, D61). Space plays back
only while the bar offers *Simulate*.

**The layout's guard rails.** No state of the job and no text can take the 3D view's room: it keeps
at least `theme::size::view_min` (two fifths of the window each way, at least 320 × 240 points),
`PanelSizes` bounds every panel size, dragged or restored, and the rows above the canvas scroll
beyond `theme::size::canvas_min`. The ribbon and the status bar have fixed heights in every state:
the ribbon's groups stay in one row (icon-only buttons in a narrow window, `theme::ribbon_compact`,
the name in tooltip and accessibility label), and the status bar's slots depend on its width alone
(`status_bar::slots`, the job's status first), and so does the program bar. Text longer than its room is cut
with an ellipsis, whole in its tooltip, never wrapped a letter per line. The least window is 800 ×
600; `layout_tests` check these sizes after every scripted step (`Script::checked`) at 800 × 600,
1280 × 800 and 1920 × 1080.

**The ribbon** (`ribbon.rs`, `ribbon_tests.rs`) holds tools: buttons that act on the job (create an
element, undo) or open a file, a window or a dialog. It shows no state of the job: no status line,
verdict, export state or last result beside a button or in a group. The job's state decides only whether a tool is enabled, with the reason in its tooltip, and
which one button is in the accent. No text field, drop-down or checkbox: what a tool needs typed or
chosen is in the inspector (a new job is for the Preferences' default machine, else the library's
first, changed on the Machine node; a part is read in the units its file states, STL in mm, changed
in its inspector), and a file is picked in the file dialog or dropped, never typed. No note stands
under or beside a button: what it would say is in the button's tooltip and accessibility
description. A new part, setup or operation starts from a ribbon button, which opens its editor in
the inspector or the file dialog; a new tool from *Add tool* or from the tool library (its window's
*Add to job*, an operation's Tool choice). A button that only selects a node of the job tree or only
opens a tab of the bottom panel is no tool and is not in the ribbon. One action has one name
wherever it appears. At most one button of the window is in the accent, the next step of the job's
state (`Shell::primary`: *New job* or *Import part…* in the ribbon, *Calculate* or *Export G-code…*
in the program bar), and never a disabled one. Every tooltip says in plain words what the
action does, then why it is disabled, its keys, and last, dimmed, the commands it runs (D60).

**The status bar** (`status_bar.rs`) holds the job-wide context and state and does nothing: the
job's status (the command running while one runs, else how many operations are out of date, failed
or not verified, in the verdicts' colours), the display units, the bounding boxes of the part and
the stock, the machine, its controller dialect and its axes. The selected setup's export state is
the program bar's. It has no button: what clears a state is the program bar's (*Calculate all*,
*Calculate setup*) or the job tree's.

**The job tree** (`job_tree.rs`, D56) is the navigation model and the setup selector, in the order
work is done in the shop: the Job; Machine; Tools, the job's own under the library each comes from and
under *Not in a library* (a library's row opens the library's window at it; a library's other
tools are no rows, so a long library does not make the tree long); Parts; then each setup with its properties
(Stock, Origin, Workholding, Clearance) in one group, its operations in run order in a group of
their own, and its Program after both, each row with its status in the Verify tab's words. The
top-level nodes are headings; a node selected while a fold hides it unfolds the rows above it
(details in `job_tree.rs`). **One setup stays quiet**: while a job has one setup (or none yet) and
no second is being added, the setup has no row of its own: its properties, operations and program
are headings of the job, the setup's node gives way to its properties, and nothing but the Job tab's
*Add setup* says "setup"; a new job's first setup is its stock and origin, chosen as the job's
properties and named `top`. With two or more, each setup is a heading with its groups under it. Only
the display is quiet: the setup is in the job as the format has it (`Shell::quiet_setup`,
`job_tree/quiet_tests.rs`). Rows are built as data (`Shell::tree_rows`) and drawn after, so the tree
is tested without drawing it; each row's accessibility label names its node ("Operation pocket").
**A row edits structure, never a value**: it selects its node and runs no command, with three
exceptions, each one command, one undo step and no question, which no other area offers. *Deleting*:
the bin on the hovered or selected row of a tool, a part, a setup (with two or more) or an
operation, and the Delete key on the selected or focused one (`op.remove` for an operation, one
`job.edit` for the rest; a setup goes with its operations; `job_tree::bin_of`,
`editors/tests/footer.rs`). The machine, a program, a heading, a setup's properties and a
placeholder have no bin: a job has one machine, a program is a result, and a quiet setup is the
job's stock and origin. A removal the validator rejects changes nothing and its error is in the
Messages tab. *The run order*: an operation's row dragged within its setup, or Alt+Up and Alt+Down
(`op.move`, `job_tree/order_tests.rs`). *Switching an operation on and off*: the *In program*
switch on its row, or the P key (`op.update` of `enabled`, no calculation).
A switched-off operation's toolpath is hidden in the view at once by a mask, and its setup is out
of date, so an export recalculates first (D61) and never drops an operation from a verified program
without the oracle verifying the result (`job_tree/switch_tests.rs`). The eye on an operation's, a
part's or the stock's row, or the H key, only hides it in the 3D view: view state, no command, no
undo step, no status change, not saved, and a job opened starts with everything shown (D77). The
groups (the parts, a setup, its properties, its operations) have one too: it hides everything under
it whatever their own eyes say, each keeping its own state, so showing the group again shows what
was shown before; a row hidden by its group is muted. These eyes are the only place the parts and
the stock are hidden: the 3D view's header has no checkboxes for them (`job_tree/eye_tests.rs`).
**The Job** is the tree's first row, its name as the row's value, and
is selected while no other node is: a click on it, into the tree's or the 3D view's empty space, or
Escape in the tree selects it, and its inspector is the job's own editor (its name); the machine,
parts, setups and programs are on their own rows (`editors/overview.rs`). Any node of a setup makes
it the active setup, which the view, the bottom panel, export and new operations follow. What points
somewhere (*Locate*, a message, a pick) selects a node. **Placeholders only navigate**
(`job_tree::Todo`): what the job still needs (the machine, a part, a setup, an operation, the
calculation) shows as a row where it will be, exactly one marked as the next step; its label starts
with `job_tree::TODO` (in `LOCAL_PREFIXES`), it never blocks other work and runs no command, it
shows where its step is done. A tool is no step: an operation's Tool choice offers the library's
tools too (`editors/tool_choice.rs`), and applying copies the tool into the job in the same
`job.edit` (one undo step), never over a job tool of the same id. A failed calculation shows on the
operations whose lines hold its blocking findings; the setup's others read "not verified". Tests:
`job_tree/tests.rs`, `job_tree/todo_tests.rs`.

**The inspector** (`editors.rs`, `editors/`) shows the selected element and changes it, and nothing
else: no state of the job as a whole, of another element, or a list of what the job tree lists. Its
actions are those that change the selected element: its form with *Apply* and *Cancel*, its modes
(*Select geometry*), what fills its fields (the library's feeds for an operation), and the selected element's own entry
in the user's tool library, which is the same tool or preset kept outside the job (a tool from a
library is edited into it by *Apply tool*; *Save feeds to library*, after a prompt and outside the
job's undo; *Detach from library*; the library as a whole is managed in its own window). It runs no tool of the ribbon (no Calculate, no Export), deletes nothing (the tree does)
and creates nothing but the new element whose editor it is. It may point to where the selected
element is shown at length (a program's G-code and Verify tabs), running no command. A collection's
heading (Tools, Parts, a setup's Operations) shows its name and count, since its rows are the list;
a Program's inspector shows its state, its files and, while export is locked, why: a program is a
result of its setup, so its inspector changes nothing (`editors/nodes.rs`, `export_tests.rs`). A
part's inspector holds what describes the part, its pose typed (position and rotation) and the
anchor they are typed for (D87, §3): its *Position* is the anchor's, its rotation turns about it, and
a new anchor, one `job.edit`, never moves the part (`anchor.rs`). Its *Align with stock* puts the
anchor on the same point of the stock's box (a drawing's plane on its top), one `part.transform`
(`align.rs`). The tools that arrange it act on the selected part from the Geometry tab (*Arrange*:
*Align*, which opens the part's inspector at *Align with stock*, *Lay flat*, *Move / turn*),
disabled with the reason without one (`arrange.rs`); they leave the anchor alone. What
a field, a heading or a group is for is in its tooltip and description (a field's hint first in its
label's tooltip), and only errors, warnings and states (out of date, switched off, from a
library or not refreshed, unsaved) are lines of their own (`form.rs`, `ribbon_tests.rs`).

**Editors and validation** (`editors.rs`, `editors/`, `form.rs`). An editor is a form over a value
of the job: it knows which field is a number, a choice or a list, not what values mean. Applying
sends one command (one undo step) with only what changed; an unchanged form sends nothing. A field
that does not read as its type (`abc`, `inf`, `NaN`, `1e400`, `-2` for a count) is an error beside
it, and nothing is sent. What values mean is the job validator's alone: the editor runs
`job.validate` through the `Dispatch` on the job as the edit would leave it, so there is no second
set of rules in the UI. Each problem is marked beside its field (`Form::mark`, by pointer) and
listed in the Messages tab, and nothing is sent while there is one; leaving a field runs the same
check once per change, sending nothing. An existing item is deleted in the job tree, never in its
editor. A required field is never hidden under "Advanced", and a collapsed section opens while a
field in it is marked. Defaults are never made up: a new operation's feeds, step down and stepover
come from its tool's preset for the stock's material, saying so; its stepover, retract, leads and
allowances else from the preferences' defaults of new operations (`prefs/new_op.rs`, D120), saying
so; or they stay empty and required. The
preset is the closest one (M2h.2, `editors::preset_for_material`, for the new operation and the
library's feeds alike): the material's own, else one of its class (a plastic, a wood) without a
kind, else one of its class with another kind, which a note names; never another class. With
none of these, the tool's default preset (one without a material, M2h.3) fills them, named as
"from flat6's default". An
empty field shows the default it stands for (tested against the strategies' constants and the job
crate's). Enums show in words (`labels.rs`, each table tested against the job schema so no variant
shows raw); the values written stay the format's. The tool axis is shown from the operation's own
value, never assumed +Z (rule 7). Tests: `editors/tests.rs`, `editor_tests.rs`, `words_tests.rs`.

**Display units** (§3). One module converts and formats every length the shell shows or
reads (`units.rs`); no other code scales a length. A field's unit is the one its label names, and a
form reads a field by that unit, so what is shown and what is sent never disagree. A form keeps
the exact value behind each rounded text it shows: a field left alone writes that value, is no
change (not marked as changed) and sends nothing. A form shows the units it was loaded in, and the
preference does not change while an editor has edits not applied. Texts the engine returns (a
validator's or the verifier's message) stay in its mm; the shell's own texts around them name
their unit. Tests: `units/inch_tests.rs`.

**Calculation is manual** (D42). An edit marks the operations it affects out of date; *Calculate*
runs `job.run` (`session: true`) for a setup: generate, post and verify in one command, never one
without the others, so the view and the report always agree. The setup is the unit, because the
oracle verifies a setup's program as one sequence on one stock. An operation is out of date when
the next calculation would plan it again (`toolpath.plans`, keyed by the session's plan cache,
M2g.3): an edit no strategy reads (an operation's feeds, the machine, the order of operations that
do not read the material) leaves the operations as they were and the program *to verify*. When
the engine cannot say, the job's own comparison stands in: anything an operation's result depends
on differs from the job as its setup was calculated (the machine, the parts, the setup without its
operations, its tool, itself, or an operation before it). Comparing jobs rather than collecting
edits makes an undo back to the calculated state current again. `job.run`
hands out no report of a program the oracle failed, so after `verification_failed` the shell runs
`sim.render_png` for the findings and `sim.stock` for the failing path; both take the run `job.run`
judged (Reuse, §9). Whether automatic recalculation is fast enough is open (roadmap, "Open").

**Verification and export.** The UI judges nothing; it shows what the engine returned.

* **No export without a passing verification.** *Export G-code* runs `job.run` with `session: true`,
  the setup and `output`, the engine's only G-code write path: it writes only files the oracle
  passed, those of the run the session judged for identical inputs (the Calculate before it) or of
  a fresh generate, post and verify. The UI writes no G-code itself. Export is locked,
  with the reason in the program bar, on the program node and in the tooltip of the disabled
  *Export G-code…* (`Shell::export_block`),
  while the setup has no enabled operation, is not calculated, or its calculation failed or has a
  `block` finding. The written files' sha256 is compared with the program the G-code tab shows, and
  a difference is an error.
* **A stale program is never exported** (D61). Exporting a setup whose program is out of date asks
  "Program out of date – recalculate?": *Recalculate* calculates the setup and exports only if the
  oracle passed it; *Cancel* exports nothing and runs nothing. No keyboard shortcut exports.
* **Never a clean pass while warnings stand** (D57). The verdict (`findings::Verdict`) is "passed"
  only without warnings, "passed with N warnings" in the warning colour (a leftover,
  `unexpected_leftover`, among them), "failed with N blocking findings", or "not verified". Export
  needs no acknowledgement for a warning (a leftover is uncut material the operator can see, not a
  gouge or a collision); blocking findings lock it. The status bar, the program node and the job
  tree use the same words.
* **Warnings cannot disappear silently.** Findings stay in the Verify tab while the job is the one
  calculated; they can be acknowledged (dimmed), not hidden. Grouping them is presentation only:
  none is hidden, and the groups' counts add up to the report's (`findings_tests.rs`).
* **Units and context are always visible:** units, the part's and stock's bounding boxes (§3), the
  machine, dialect and axes in the status bar, against a wrong unit or machine.
* **No stale passing path beside a failure.** For a setup whose last calculation failed the shell
  drops `view.scene`'s older toolpath (`failed_view.rs`) and draws the failing program dimmed with
  its findings marked; an out-of-date toolpath is drawn dimmed.
* **Placement problems are notices, not validator errors** (D59). A part outside its stock or a
  stock longer than a machine axis travels is a warning and an outline in the 3D view
  (`placement.rs`); the job stays valid and the oracle still judges the program. Placement presets
  are one `job.edit` each, worked out in the setup's workpiece frame (rule 7).

**Messages** (`messages.rs`). Every action that runs commands starts a scope; every error, warning
and note its commands return goes to the Messages tab, with an error's problems under it. Each code
has one explanation: the engine's table (`pathcraft_engine::explain`) or, for the shell's own codes,
`messages::UI_EXPLANATIONS`, tested to cover `messages::code::ALL`; the Verify tab uses the same,
and `findings::PART_EFFECTS` (tested against the oracle's codes) says what a kind means for the
part. What moves a message to *Earlier*, and the caps that count what is not kept, are in the module
docs: nothing goes without a trace (rule 2). A message's button goes where it points.
Control-channel commands add no message.

**3D view and playback** (`view3d/`). The view draws `view.scene` (§9), run after the job changed,
after a Calculate and on another setup, not every frame. Scene and playback data are checked as they
are decoded (bad base64, wrong lengths, non-finite numbers, indices out of range, counts beyond caps
are errors, never a panic or a partial scene). Only drawing needs a GPU (feature `wgpu`), and wgpu's
errors are caught through error scopes and shown. Nothing assumes a +Z tool axis: picking casts
along the view direction, the origin and triad follow the frame's axes, the tool is drawn about its
own axis (rule 7). The camera is orthographic, the frame's Z up, with no roll (the owner,
2026-12-06). It is turned by dragging and by the **view cube** in the canvas's top left corner
(`view3d/view_cube.rs`, M2g.11): each of its 6 faces, 12 edges and 8 corners looks from there in the
workpiece frame, never the machine's, and fits; each is a button by its name in the accessibility
tree (*Top*, *Top front*, *Iso* for the top front right corner), the triad's arrows start at its
centre, and the banners over the canvas keep out of its square (`triad_rect`, `banner_rect`). Its
arrows turn the view 90° about Z or tilt it 90° (no roll), and its menu (*View options*) holds
*Isometric*, *Fit all* and *Fit selection* (M2g.12); a move eases over a fraction of a second where
egui animates, at once where it does not. On a canvas narrower than 480 points its arrows and
menu show only while the pointer is over it, and stay buttons in the accessibility tree (M2g.13).
The key F fits the view and 1 to 4 turn it to *Top*, *Front*, *Right* and *Iso* (`actions::SHORTCUTS`). Picking runs no command; a click runs one only in *Lay flat* (below).
Outside the geometry mode nothing filters what a click and the hover pick: the pick rules decide.
The selection filter (owner, 2026-12-06) lives in the geometry mode: its banner shows one chip per
kind of `view3d::filter::PickKind` the operation can use (a drill's circles and contours; circles
are the drawing's full circles as `view.scene`'s `curve_circles` marks them, the ones drill
drills; a waterline's faces of its 3D part, §3 "Face selections"), all on at the start of each choosing, none with one usable kind; a chip switched off
leaves its kind out of the click, the hover and the keyboard
(`view3d/filter.rs`). An operation's geometry is never typed: *Select geometry* in its editor starts
a selection mode in which a click on a contour of its part adds or removes it (for an operation
that reads faces, a click on a face of its solid, picked where the ray through the pointer meets
the solid first), and the mode's *Done*
puts the choice into the editor's form (faces with the file they count in), which the editor's *Apply* sends as one edit, one undo step;
the mode itself changes nothing. While it is on, the area the operation would cut with the contours
chosen is shaded under them, read with `op.region` once per change of the choice, never every frame
(`geometry_mode.rs`). **A part is arranged only by `part.transform`** (`arrange.rs`): the
*Arrange* buttons, *Align with stock* (`align.rs`), *Lay flat* (a click on a facet of the
part's convex hull or a planar face of its own, never a curved face, turns it down; the faces
it rests on are recommended, every other is offered with its reason, M2h.8; `lay_flat.rs`,
`view3d/face.rs`, `mesh/src/lay.rs`) and *Move / turn* (handles dragged in the view under a
ghost of the result, sent on *Done*, `move_turn.rs`, `view3d/handles.rs`) each send steps in the
frame the view shows, never a matrix,
as one `part.transform`, one undo step. **Copies are placed only by `job.nest`** (`nest.rs`):
the Geometry tab's *Nest parts…* opens the active setup's nesting editor in the inspector
(copies and turns per part, the gap, attempts, seed), whose *Nest* is one `job.nest`, one undo
step; each instance is drawn where it is placed and picked by its id, which selects its part. The exact quarter turns and mirrors are the engine's, and
so is a drawing's rule: a button or handle the engine would refuse (`drawing_refusal`) is disabled
or not drawn. **Playback shows what the oracle checked:** the stock comes from `sim.stock`,
the oracle's stock model, never from the toolpath preview, and the path is the program as the oracle
read it. Playback runs in machine time from `sim.stock`'s segment times, at 1× to 100× (the bar
shows elapsed and total machine time). The stock follows the step shown through `sim.advance` within a per-frame budget measured
by the front end's `WorkClock` (which decides only how much a frame does), the clock waiting for
the stock where it cannot keep up, and only the rows of the stock mesh around the changed cells are
rewritten (`view3d/playback.rs`, `simulation.rs`). The G-code tab's current line follows playback.

**The machine editor.** A machine definition (`pathcraft.machine/1`, §5) is edited with one field
table, a group of fields per axis the definition has (`editors/machine_fields.rs`), in two places.
A job's own machine (`machine.inline`) is edited in the Machine node's inspector, checked by
`job.validate` and sent as `job.edit` like every value of the job; a library machine becomes the
job's own with *Edit machine in the job*. The machine library's machines are edited in their own
window, which is not modal: the engine reads none of their files and writes none, so the window
checks a definition with `machine.check` (the format's validator and the dialects of the build,
`machine.dialects`), stores the text it returns as `machines/<file>.json` of the configuration
directory, where every front end looks machines up (§9), and hands the machine to the session with
`machine.add`. Only a machine of the user's own is changed in place: a built-in one, or one of a
directory given at start, is duplicated under an id of its own, so no edit hides a machine the
user did not write. Edits that are not applied are never dropped unseen: the window and PathCraft
stay open until they are applied or reset (`machine_library.rs`).

**The tool library** (D58). Tools live in persistent libraries in the user's configuration directory
(`tool-libraries/`, `pathcraft.tools/1`, `pathcraft_job::ToolLibrary`, §3), read with caps and checked with the job
validator's tool checks through `tools.load` and `tools.check`, the parser CLI and MCP share. A tool
added to a job is copied into it with the library it came from, so a job stays complete on its own
(`tool_library::Link` is how a copy stands to the libraries; the paragraph below says what follows
from it). The libraries the job names are browsed where a tool is chosen (an operation's Tool choice
offers their tools, each copy linked and its library named in the job; a job that names none, or
none that is on this computer, is offered the library the window shows, and a copy from it is
linked to that library, which the job then names too) and a library is managed in its own window
(Job tab, *Tool library…*), which is not modal. A library's own tools are never nodes of the job
tree, since a library gets long: the tree has one row per library the job uses, over the job's
tools from it, and a click on it opens the window at that library
(`tool_library/link_tests.rs`, `library_link/tests.rs`). There every value of a library tool is edited and checked by
`tools.check` before it is stored, and edits that are not applied are never dropped unseen: they
stay with their tool, and closing PathCraft asks about them first (`tool_library/edit.rs`).
An operation's editor compares its feeds and speeds with its library
tool's preset for the stock material and, where they differ, loads the preset into its fields
(applied as any edit) or saves its values as that preset (after a prompt, outside the job's undo;
the refresh below then brings it to the job's copy), the one place a single preset is saved (`editors/library_feeds.rs`).
Library files of the user's are imported with `tools.load` and merged (a clash of ids asks once per
import) and exported with `tools.save`, which writes through the host (`tool_library.rs`). The demo
tools of a fresh installation take their presets from cited public sources
(`crates/job/src/demo_tools.rs`, `ATTRIBUTION.md`), never a vendor's library (rule 8), each marked
as demo data to check against the tool maker's figures. An unreadable library file is left as it is, never
overwritten or moved unread, and a save goes to a file of its own (`libraries.rs`,
`tool_library/tests.rs`).

**The library as the one source of a job's tools** (D119, the owner, 2026-12-13; built in M2i).
A tool is edited in its library, and a job keeps a copy of each of its tools with the library it came
from: the copy is what the job plans from, so one job file gives one program on every computer,
which verification and its receipts (D104) rely on; a live link without the copy was rejected for
that reason. On opening a job, and when a library changes while it is open, the app refreshes the
linked tools from their library, with a notice naming each tool and each field that changed, as one
undo step that leaves the job changed until it is saved; nothing changes a job's tools unseen
(rule 2). Editing a linked tool in a job edits the library tool; *Detach from library* makes a tool
the job's alone. A library missing on another computer leaves the job on its copies, with a notice.
The CLI and MCP plan from the job file alone and refresh only through `tools.sync`. The libraries are
files in the configuration directory's `tool-libraries/`, beside the other settings; a job lists the
libraries it uses, and a new job starts with the Preferences' default ones. A library goes by its
`name` (a file without one by its file name without `.json`), which is unique among the libraries
loaded: of two files with one name the first by file name is used, and a notice names both; a file
that is no valid library is a notice and is left as it is. One implementation decides this for
every front end (`pathcraft_engine::libraries`; the front end hands in the files' bytes, so the
engine reads no directory), and `tools.list` shows the result. Names are compared as written
(`Shop` and `shop` are two libraries) and carry no outer white space. The `tools.json` of
installations older than the folder is copied into it once by the desktop app, as "My tools" unless
it has a name, to a file and under a name no library there has, with a notice, and is never written
or removed. That the copy was made is a note beside it (`tools.json.copied`), not the folder's
existence: while the old file is there without the note, every start of the app makes the copy or
says why it could not, and the CLI and MCP, which write nothing there, read it where it is as one
more library. A job tool is linked to the library tool whose
library its `library` names and whose id is its `library_id`, or its own `id` without one.
`tools.sync` gives a linked tool the library tool's data and presets and leaves its T number, its
id, the link and the job's `libraries` alone; it reports every changed value, and a library tool
the job would not be valid with stays unrefreshed with a warning (`commands/libraries.rs`). In the app the refresh is that command
on the open job: it runs when a job is opened and when a library changes, never by itself after
that, so a refresh the user undid stays undone until the next of the two. *Apply tool* on a tool
from a library is all or nothing and one undo step: the job the edit would leave is validated, the
library tool is checked and written (it keeps its own id, T number, notes and group; the tool's
Name and T number in the job are the job's own), then the job is edited; its other copies of the
same library tool take the values in that edit when the job is valid with them, and are named in a
message otherwise. The library is outside the
job's undo: Undo puts the job's copy back, which then shows as *not refreshed*
(`library_link.rs`, `library_link/tests.rs`; the CLI's `tests/tool_libraries.rs` holds one job
file to one program across a library's change).

**Files and dialogs** (`files.rs`; the app's `dialog.rs`, `settings.rs`, `folder.rs`). Dialogs,
drops and recent files only pick paths; opening, saving, importing and exporting stay commands. The
app's `FileDialog` is rfd: on Linux the XDG desktop portal only (feature `xdg-portal`, libdbus
loaded at run time, `zenity` as fallback), elsewhere the system dialog. rfd's GTK3 backend is not
used: GTK is LGPL and links a C library at build time, which the Linux build needs nowhere else
(§13). rfd reports failures only to `log`, so the app reads its log while a dialog is open to tell a
failure (shown, rule 2) from a cancel. Settings live in `$PATHCRAFT_CONFIG_DIR`, else the platform's
configuration directory; `recent.json` (`pathcraft.recent/1`), the tool libraries of `tool-libraries/`, `ui.json` and
`prefs.json` (`pathcraft.prefs/1`, the Preferences: tooltips, display units, the defaults of a new
job (its tool libraries among them) and of new operations, the order the tool libraries are listed
in, the folders the dialogs start in, the G-code sender's command line of *Send to machine* (D148;
its file goes to `pathcraft` in the platform's cache folder); in groups with a search, `prefs.rs`, `prefs/groups.rs`) are the app's own files, and a malformed one is a
start-up notice, never a panic. **A preference never changes a program** (D120, the owner, 2026-12-13): it
changes how the app behaves and what it shows, and it may set a default that a new job or operation
starts with, which is then the job's own value; how a job becomes G-code is the job's and the
machine definition's alone, so one job file gives the same program on every computer. A job with
unsaved edits is replaced (New, Open, a drop, *Close job* (`job.close`, back to the start screen),
closing the window) only after *Save changes* / *Don't save* (`discard: true`, as CLI and MCP send it) /
*Cancel* (`basics.rs`). **Autosave** (`autosave.rs`; the app's `autosave.rs`): while the job has
unsaved edits it is written at the Preferences' interval, off the UI thread and atomically, to
`autosave/<slot>.json` (`pathcraft.autosave/1`: the job, its file's path, when) in the configuration
directory, never over the job's file, and removed once nothing is unsaved or the app closes; each
running app holds a lock on its slot, so only files of an app that is gone are offered at the next
start (*Recover*, opened unsaved for its file by `job.open` with `job` and `path`; *Discard*;
*Later*); one that cannot be recovered (over 16 MiB and 8 KiB, the job format's cap and room for
the rest, not JSON, not an autosave, a job that does not open) is a start-up notice and is renamed
`<name>.bad-<time>`, never deleted unread nor offered again.
The start screen's examples are the built-in ones, or the jobs of
`$PATHCRAFT_EXAMPLES` (§9, "Where the data comes from"); a built-in example is saved only with
*Save as…*. Wayland drops are open
(roadmap, "Open"). Tests: `file_tests.rs` with the harness's `FakeDialog` and `MemSettings`.

**Theme and accessibility** (`theme.rs`, `icons.rs`, `fonts.rs`). Dark theme only, defined in one
place. Every text colour reads at WCAG 2.2 AA (4.5 : 1) on every surface it is drawn on
(`theme::text_pairs`), and the focus ring at 3 : 1 against its neighbours, both tested
(`theme/tests.rs`). A visible ring (`theme::focus_ring`) marks the keyboard focus while the keyboard
was used last. The job tree is one Tab stop walked with the arrows, Home, End and Enter
(`job_tree::tree_move`, selecting only); Tab reaches the ribbon in order. Accessibility labels are a
button's text and a field's whole label with its unit ("Cut feed (mm/min)"); a button whose short
text needs its context keeps a specific name that contains the text (an editor's *Apply* is "Apply
operation"), so that tests and agents tell the editors' buttons apart. Icons are drawn in code. Text
uses egui's bundled fonts, the one font exception of rule 8 (D45), so there is always a font; fonts
in `PATHCRAFT_FONTS_DIR` (at most 32) go in front, each parsed with skrifa first because egui panics
on a font it cannot parse. Screen-reader support (`accesskit`) is off (roadmap, "Open"). Tests:
`a11y_tests.rs`.

**Shortcuts never fire while typing** (`actions::SHORTCUTS`, `actions::When`). A key runs the code
its button runs, so the same commands, and the button's tooltip names it; a key with no button
(Alt+Up/Down, which move the selected operation) runs what its gesture does (`actions::GESTURES`)
and the row's tooltip names it. In a text field only keys no field uses fire (Ctrl+N/O/W/S/Shift+S,
the panels' Ctrl+B/I/J), and Enter applies the editor; Ctrl+Z and Ctrl+Y are the field's own undo.
Plain keys fire only while no widget has the focus (Delete, H and P also on a focused tree row). No key
fires while a prompt is open (`basics_tests.rs`).

**The control channel.** `pathcraft --control <port>` lets an agent drive and look at the running
app: off unless the flag is given, bound to 127.0.0.1 only, every connection opened with a token,
because any local program or web page can reach a loopback port. Requests run on the UI thread at
the start of a frame, so they never interleave with a UI action, and `command.run` goes through the
same guarded `Dispatch`. Protocol: [control-protocol.md](control-protocol.md).

**Headless tests and snapshots.** `pathcraft_ui_egui::harness` (feature `harness`) runs the shell in
`egui_kittest` with no window, display or GPU, so UI tests run in `cargo test` on every CI platform.
The accessibility label is the test handle: tests and agents find widgets by it; `Script` clicks,
types and chooses by label and records the commands each step ran. Pixel snapshots need a GPU or
software adapter, outside `cargo test`: `cargo run -p pathcraft --example snapshot --features
snapshot -- shell.png` (or a screen name, `--all <dir>`, `--size WxH`) scripts the shell to a screen
and renders it offscreen; the screens are listed in `apps/pathcraft/examples/snapshot.rs`.

## 10. Determinism

Requirement: the same job + same PathCraft version gives **byte-identical G-code** on every
Tier 1 platform (§2, "Platforms and toolchain"), wasm included. CI enforces it by comparing the
same goldens on all of them. Shared goldens keep CI exact, and a
user's file can be reproduced bit for bit when they report a problem. Safety does not depend on
it: the oracle verifies every program on the platform that produced it.

| Source of nondeterminism | Rule |
|---|---|
| Hash-map iteration | No `HashMap`/`HashSet` iteration in anything that influences output. Use `BTreeMap`/`IndexMap`. Enforced by the `disallowed-types` list of the workspace `clippy.toml`, with an allow-attribute and comment where only lookup is used. |
| Parallelism | `rayon` only as an order-preserving map of independent items (`strategy::par`, `oracle::par`), each item writing only its own result. No parallel float reductions; budgets, counts and orders that accumulate across items are evaluated sequentially over the ordered results. `xtask golden` runs each case with `RAYON_NUM_THREADS=1` and `=8` and compares bytes. |
| Transcendentals | `sin/cos/atan2/sqrt…`: `sqrt` is IEEE-exact. Everything else goes through the `libm` crate (pure Rust), wrapped in `geom::m`, never `f64::sin`. Platform libm results differ in the last ulp. `disallowed-methods` enforces this. |
| Dependencies | A dependency that influences output (offset kernels, geometry, import) is audited for `std` transcendental calls before it is adopted, and the audit is recorded in `ATTRIBUTION.md`. One that uses them is fixed upstream, forked, or kept out of output-affecting code. The cross-platform golden comparison catches any slip. A STEP part's mesh is PathCraft's own arithmetic, its ISO 10303-21 reader included (§3). Nesting (sparrow on jagua-rs) calls them, so its placements may differ between platforms: they are a command's result stored in the job, and G-code is made from the stored placements only (ATTRIBUTION.md, "Nesting"). Goldens use parts generated in code. |
| FMA / fast-math | Rust never fuses implicitly. `mul_add` is banned outside `geom::m`. |
| Float formatting | `core::fmt` (exact, platform independent) via `post::fmt_fixed`. |
| Time, randomness, environment | No timestamps, user names, hostnames or paths in output. Optional header metadata comes only from the job. Any RNG is seeded from the job. Nesting (§11, "The `nest` exception") takes its seed from the job and a count budget, and its placements are stored in the job, so G-code never depends on its search. `Instant::now` and `SystemTime::now` are disallowed methods, except in the desktop app (`apps/pathcraft`): its `FrameClock` (the `WorkClock` of `pathcraft-ui-egui`), which bounds how much playback work a frame does, and `autosave::now_unix`, which stamps an autosave file; neither reaches a command's result, a job or G-code (§9.1). The other exception is in the measurements of dev tools and examples (`xtask`, the benches). The engine's thread in the app (§9.1) changes only when a result is taken, never what it is. |
| Inverse kinematics | Solution choice follows the fixed policy in §5.1 (hints, least travel, fixed tie-breaks). No iterative solver whose result depends on start values or thread count. |
| IDs | Op ids and region ids are deterministic (sequential, or derived from the input). No UUIDv4. |
| Inputs | Part files are hashed. Import is deterministic (stable triangle order). |

Golden tests (`tests/golden/<case>/`) store `expected.nc` (one `expected.T<n>.nc` per file of a
split job, named as `job.run` names them, §5) and `expected.verify.json` for the job `corpus/<case>/job.json`.
The corpus runs on every dialect of the build (M5.21): the job as written, on its machine's own
dialect, has its goldens in `tests/golden/<case>/`; the same job on the same machine with each
other controller has them in `tests/golden/<case>/<dialect>/`, unless the case's `expect.json`
names that dialect as a skip with its reason. Adding a dialect to `post::dialects::all()` adds it
to the corpus: every case then needs its goldens and floors, or a skip, for it.
`cargo xtask golden --bless` rewrites them, and the diff is reviewed in the PR. CI runs goldens on
every Tier 1 platform plus `wasm32-wasip1` (via wasmtime).

---

## 11. The wasm boundary

* **Must compile to `wasm32-unknown-unknown`**: geom, mesh, tool, kin, job, ir, import, strategy,
  nest, linking, post, gcode, oracle, reference, engine. CI job: `cargo xtask wasm-check`.
* Rules for those crates: no `std::fs`, `std::net`, `std::process`, `std::thread::spawn`, or
  `std::time::Instant` (no wall-clock time at all: `Host` offers only `read` and `write`; a
  report that needs the time would get it through a `Host` method). No C/C++ build
  dependencies (no `cc`, no `bindgen`), and no `getrandom` (one exception, below: `nest`).
  `rayon` sits behind the default-on `parallel` features of `pathcraft-strategy` (forwarded by
  `pathcraft-engine`) and `pathcraft-oracle`, and is a dependency of native targets only, so a
  wasm32 build runs the same loops in order, feature on or off, and starts no thread.
  `strategy::par` and `oracle::par` are PathCraft's own uses of it: independent items (raster
  passes, waterline levels, Z-level faces, the oracle's tiles and moves) mapped in order,
  everything that accumulates across them taken in order afterwards (§10). Under `nest`, sparrow's
  separator also runs its workers with rayon, on wasm32 too (ATTRIBUTION.md, "Nesting").
* I/O is bytes in and bytes out (`&[u8]` importers, `Host` trait in engine).
* **Native-only features.** A portable crate may have a feature that only native builds turn on,
  listed as `native_features` in its `[package.metadata.pathcraft]`; no crate has one at
  present. `cargo xtask layers` checks that such a feature is off by default, enables only
  optional dependencies, and is only turned on by another portable crate's native feature; the
  native-only walk does not follow it, and `wasm-check` builds without it.
* **Gated features.** `nest` of `pathcraft-nest` is off by default and turned on by
  `pathcraft-engine`'s default `nest` feature (without it `job.nest` is `unsupported`); `cargo
  xtask ci` lints and tests the workspace with it, `layers` and `wasm-check` check it, and
  `deny.toml` checks its graph (`GATED_FEATURES` in `xtask`). `step` of `pathcraft-import`, the
  STEP import (§3), is off by default and turned on by `pathcraft-engine`'s default `step`
  feature, so the gates, `wasm-check` included, build it with the engine; it adds no dependency.
* **The `nest` exception** (owner, 2026-11-23): `nest` alone may reach `getrandom`, and on
  wasm32-unknown-unknown `web-time`, `wasm-bindgen` and `js-sys` (a JavaScript host), so that
  nesting runs natively and in the browser. `getrandom` is linked but never called (sparrow's
  generator is seeded from the job); jagua-rs reads the clock only to stamp solutions, and it
  decides nothing. The search is bounded by a count budget, never the clock, and G-code is made only
  from the placements stored in the job (§10). `cargo xtask layers` holds the exception to that
  crate and feature (`FEATURE_ALLOWANCES`); every other path to these crates fails.
* Native-only crates: `tokio` (if a front end ever uses it), `wgpu`/`eframe` (ui; eframe does
  have a web backend, but the browser build is a later decision), `rfd`, `clap`, and
  `serialport` if a sender ever lands; for L0–L5 also `web-time`, `wasm-bindgen` and `js-sys`
  (the clock and a JavaScript host), outside the `nest` exception.

---

## 12. Multi-axis design

PathCraft targets 3-, 4- and 5-axis milling; v1.0 machines in 3 axes, the 4th axis follows
(M6 indexed, M7 wrapped and simultaneous), then 5-axis (3+2, then simultaneous). A released,
proven 3-axis core comes before the rotary oracle and rotary posts (the tri-dexel stock comes in
v1, for +Z tools, so the thread mill is verified on it, D90), and formats that are
multi-axis from M0 need no migration later. The rule
for v1: **every format and interface already has its multi-axis shape. The 3-axis
implementation fills in one case and rejects the others with `unsupported_axis_mode`.** Later
milestones add implementations, not file-format migrations.

| Area | In the v1 format or interface | v1 behaviour | Built later |
|---|---|---|---|
| IR (§4) | `Pose` with tool axis and joint hints; `Block.axis_mode`; `Reorient` item; tool-tip feed | `Fixed`, axis +Z, no hints | M6: `Indexed` via `Reorient`. M7: `Simultaneous` |
| Job operations (§3) | `tool_axis: Fixed \| Indexed \| Wrapped \| Simultaneous` | `Fixed(+Z)` only | M6: `Indexed`. M7: `Wrapped`, `Simultaneous` |
| Job setups (§3) | `workholding`, `clearance: Plane \| Cylinder`, fixture `frame`, `Cylinder` stock | `Table`, `Plane` | M6: `Rotary`, `Cylinder` clearance, removable rotary units (D44) |
| Machine data (§5) | serial kinematic chain with rotary joints | rotary joints read and validated, never moved | M6: one part-side rotary. Later: two-joint chains (3+2, 5-axis) |
| `pathcraft-kin` (§5.1) | `Chain`, `fk`, `ik`, `unwrap` | full `fk`; `ik` without rotary motion | M6: one-rotary `ik`. Later: two rotaries, singularity handling |
| Post (§6) | `rotary` dialect table, `deg` decimals, feed conversion | no rotary words | M6: rotary output, joint-space subdivision. M7: inverse-time feed |
| G-code parser (§7) | joint-space events with A/B/C, `G93` | parsed; the oracle rejects axes the machine lacks | — |
| Oracle (§8) | `kinematics` input, own FK, pose-based `StockModel::sweep` | FK runs (identity); `Heightmap` and v1's `TriDexel` (box stock, D90) reject axis ≠ +Z | M6: `TriDexel` for cylinder stock and any fixed axis, rotary rapid envelope, holder and shank collision |
| Tool (§3) | holder stack, `gauge_length` | holder and shank checked on table setups (M6.21, D118) | M6: holder collision checks on rotary setups (M6.9) |
| Strategy trait | matches the operation's whole `ToolAxis` (`strategy::fixed_axis`), works in the workpiece frame | `Fixed(+Z)` | M6: indexed = the 3-axis strategies in a rotated frame. M7: wrapped strategies on an unrolled cylinder |
| Strategy output (§3) | `Toolpath { axis, chains }`, one fixed axis per toolpath | axis +Z | M6: one `Toolpath` per index position. M7: a `Pose`-based chain type for simultaneous work |

Readiness is tested, not assumed: an indexed tool axis on a table setup,
`job.run` on a rotary setup (planned and linked; posting and verifying it
from a job is M6.14) and G-code with an A word on a machine without A each return a typed error with a
location, and `kin::fk` and `oracle::fk` agree with hand-computed 4- and 5-axis poses.

### 12.1 The 4th axis (M6, M7)

The design the packages of M6 and M7 build ([roadmap.md](roadmap.md)), for a machine with one
part-side rotary joint: A about X in the corpus, any direction in the code. The owner's
decisions behind it are D44 and D63–D69, each named at the rule it sets.

**One rotary joint (`kin`, M6).** With the part-side motion `P(q)` (the turn about the joint's
pivot line by its angle), `fk` gives the tip `P(q)⁻¹·x` and the axis `P(q)⁻¹·(+Z)` for linear
values `x`: for a joint of direction +X, at A = +90° the tool axis is workpiece +Y. RS274's
positive turn is the other way, a direction of −X ([gcode.md](gcode.md) §2 item 15).

* `ik` for one part-side rotary joint of direction `d`: a pose with axis `u` has a solution
  only if `u·d = (+Z)·d` (within 1e-9), otherwise `KinError::Unreachable`; the angle is the
  signed angle from `u` to +Z about `d`, plus whole turns. Among the angles in the joint's
  range the choice is §5.1's (hints, least travel, joint order, smaller angle); `u ∥ d` takes
  the hint, else keeps the previous angle. The linear values follow as for a chain without rotary motion. Closed
  form: no iteration (§10). Two rotary joints stay `unsupported_axis_mode`.
* **No singularity at the joint's axis (D174).** The angle comes from the pose's tool axis
  alone, so a tip on the joint's axis, beside it or beyond it is an ordinary pose, and for a
  joint across the tool axis no reachable axis lies along the joint. What degenerates at the
  axis is a description of the tip by its distance ρ from the axis and its polar angle: there
  the angle is undefined. That description belongs to the strategies that use it (the
  `radial` policy, the unrolled plane), and each of them keeps a core around the axis
  (`min_core`, below). Everything else states a position by its height `z` along the tool
  axis in the operation frame, signed: `z < 0` is beyond the axis.
* **The operation frame** of joint values `q` is the workpiece frame moved by `P(q)`
  (`kin::part_motion`). In it the tool axis is +Z and coordinates are the linear joint values,
  so what a strategy plans there is what the program's X, Y and Z words say.
* **Round trip.** `kin::fk` of the joint values the post writes and `oracle::fk` of the values
  the reader returns agree within 1e-6 mm; the two share only `kin`'s data types (§2). The
  written values differ from the IR pose by rounding only (below).
* **Where the axis is (D63).** A setup with rotary workholding has its WCS
  origin on the joint's axis: the operator zeroes the two axes across it on the centreline, as
  is usual on a 4th axis, and an origin off the axis is `invalid_value`. The chain's pivot in
  WCS terms is then the origin, a rotary program needs no `wcs_hint`, and it does not depend on
  where the unit stands on the table. `workholding.rotary.pivot` and the machine's `pivot` place
  the axis in machine coordinates, for the envelope and machine-frame keep-outs only. Reason: a
  program computed from an assumed distance between origin and axis is wrong by that distance,
  turned, when the operator zeroes elsewhere, and the oracle cannot see it (§5, the tool-change
  note). Where the machine's `wcs_hint` places the setup's origin, it must lie within 0.001 mm
  of the pivot line in machine coordinates (`job::rotary::ON_AXIS_TOL`).

**Removable units (D44)** enter the formats as §3 says (`removable`, `body`, `rotary_mounted`;
additive, D27). The body is a machine-frame keep-out for linking and one of the oracle's
`KeepOut` inputs.

**Cylindrical clearance (M6).** The clearance surface is one type for linking, the post and
the oracle's input: a plane, or a cylinder (a point, the axis, `safe_r`) about the rotary axis.

* A tool whose axis is perpendicular to the cylinder's axis is on or beyond it when its tip is
  at least `safe_r` above the axis line, measured along the tool axis: every point of the tool
  is then at least that high, so at least `safe_r` from the axis, at every rotary angle. In an
  operation frame the cylinder is therefore the plane `z = safe_r` above the axis, which is the
  `safe_z` linking uses there. Any other tool axis is `unsupported_axis_mode`.
* The stock and every workpiece-frame fixture lie within `safe_r` of the axis (an error
  otherwise), so the part turns freely under a tool on the surface. Rotary workholding requires
  a cylinder, table workholding a plane.
* **Defaults and rapids (D64).** `safe_r` defaults to the largest distance from the axis of
  the stock, the workpiece-frame fixtures and the tops of the machine-frame keep-outs, plus
  5 mm; `clearance_r` defaults to `safe_r` (both fields are optional, an additive change, D27).
  The strict rapid policy (§3) has one more case: a G0 moves only along the tool axis, or keeps
  the whole tool on or beyond the clearance surface in whatever order its axes move. On a
  cylinder those are X, Y and the rotary joint at or above the tangent height. An index
  rotation is a G0 with the rotary word alone. Reason: a tool wholly on or beyond the surface
  cannot reach the stock, the part or a workpiece-frame fixture however the controller orders
  the axes, since only these are bound to lie within `safe_r`; machine-frame keep-outs stay with
  linking's keep-out check (§3, setups) and the oracle's fixture check (`fixture_contact`,
  [oracle.md](oracle.md) §2).

**`Indexed` (M6).** `tool_axis: { "indexed": { "joints": { "A": 60 } } }`.

* The pipeline resolves the operation's `Context` in the operation frame of its angles: the
  part mesh, the fixtures and the stock (its bounding box there, which holds at least the real
  material, so a plan may cut air and never meets material it does not expect). Every strategy
  then plans as for +Z and returns its `Toolpath` (§3); the strategies' in-process material
  starts from that box (round stock's cylinder, D117) less what the other index positions
  cut (below).
* Linking links in the operation frame, under the clearance cylinder's tangent height there,
  and writes the IR in the workpiece frame (§4): one `Indexed` block per operation in the job's
  order (never regrouped by angle), and a `Reorient` (the angle as its hint, the tip's position
  after the turn as `to`) on the clearance surface wherever the angle changes. The joint turns
  alone, so the tip keeps its place in the operation frames. In every operation frame a
  machine-frame keep-out stands at its machine coordinates minus the WCS origin's, while the
  workpiece-frame fixtures turn with the part. `ir::validate` checks that the axis changes only
  at a `Reorient` and that arcs lie normal to it.
* **Drawings (D65).** A 2D operation at an index reads its drawing in the
  operation frame: the drawing's plane is the plane normal to the tool axis, through the
  rotary axis, so one drawing serves every face of a prism. A rotary setup is verified against
  its `verify_part` or its 3D operations' part; without either it is `unsupported` (the derived
  part of D36 covers table setups only).
* **Cuts past the axis (D174; tested in M7.24).** In an operation frame a depth is a height `z`, never a
  radius, and the part, the fixtures and the stock are resolved there over their whole
  extent, on both sides of the joint's axis. An indexed operation may therefore cut below
  `z = 0`: a slot deeper than the stock's radius, a flat below the centre, a pocket through
  the middle. Nothing is special about the far side: what lies under the cutter at any `z`
  the path reaches is cut, as on a table, and the operation's own depth is what limits it.
  The tool's usable length covers the distance from the clearance cylinder to the lowest
  point, and the holder is checked against stock and part at that depth as at any other.
  Reason: with the joint standing still the cut is a 3-axis cut, and treating the depth as a
  radius would hide that beyond the axis the cutter meets the part's opposite face.
* **Material across index positions (D174).** The generator carries its own model of the
  material from one index position of a setup to the next (`strategy::material::carried`):
  what an earlier position removed is gone when a later one plans, so the later one neither
  feeds through air nor reports material over its entries that is no longer there. It is the
  generator's model, never the oracle's (D33), and it only ever holds at least the real
  material, so a plan may cut air and never meets material it does not expect.
  * The model is in slices normal to the joint's axis. Each index position keeps, per cell
    of its own frame, a height no material passes after its cuts; a reader at another angle
    turns those into height intervals per column of each slice and intersects the positions.
    It needs a joint whose axis lies across the tool axis (any other is
    `unsupported_axis_mode`), and its cell grows with the stock and the number of positions
    so that the work stays bounded.
  * The in-process material (§3) starts from it: a heightfield's tops and bounds are at most
    the carried material's top over each cell, and a section counts a column up to its top,
    so material under a gap another position cut still counts and sections only shrink
    upwards. Reason: the readers of a section take what is free at a height to be free
    above it (a plunge, a skipped level).
  * Z-level `rest` reads it per level instead (the material between a level and the one
    above it), so a slab on this side over what the other side cleared is taken by the
    upper levels and the gap under it is not cut again; `rest` at an index position rests
    on every earlier operation of the setup. Reason it is safe there: Z-level never cuts
    under an overhang, so what an upper level could not reach is out of reach below it,
    and every chain enters as into material from above the heightfield's bound.
  * Walls another position cut stand up to two cells proud in the model, and a cut that ends
    flush with the stock's edge leaves a rim of one cell (the heightfield bound's cover
    slack, `material::heightfield`); a rest pass's radial margin is at least that skin.
  * **Planned (M7.37, M7.39).** A through cut from two sides uses it: the first side stops
    short of breaking through by an allowance, and the second breaks through into the open
    side with an overlap, so that the last material removed is not a thin sheet spanning
    the cut. Reason: a web left between two opposing cuts deflects and can wind round the
    tool. Two findings come with it: `weak_section` (a warning naming the place along the
    axis where the least material connects the part to its held end) and an error for a
    plan that cuts the part free of its held end.
* **Two sides meet with twice the setting error (measured in M7.47).** A Y zero that misses the joint's axis by
  `e` (D63) displaces what is cut at 0° and at 180° by `+e` and `−e`: a step of `2e` where
  they meet, and an error in the height of the axis doubles likewise in a thickness cut from
  two sides. The oracle judges the program on the ideal machine and cannot see it; the
  owner's hardware check (roadmap M7.20) measures it with a slot cut from both sides.
* A `fixed` axis other than +Z stays `unsupported_axis_mode`: on a 4-axis machine the angle
  is given, not solved for.

**Rotary output (post; M6 indexed, M7 simultaneous).** The order is §6's: inverse kinematics,
unwrapping, subdivision, feed conversion, words. A dialect's `rotary` entry is filled only once
its facts are verified (gcode.md), as for arcs; a job that needs a rotary word on another
dialect is `unsupported`.

* **Word.** The joint's letter, in degrees with `decimals.deg` places.
* **Exact index angles.** An index angle must be a multiple of the dialect's angular
  resolution (0.001°), otherwise the post returns an error naming the nearest angles: a rounded
  index would turn every cut of the operation, and rounding moves nothing silently (rule 2).
* **Wrap and rollover (D66).** The posts write for `wrap: Continuous` only: the
  word is the unwrapped angle, and the controller moves the joint linearly to it (A720 is two
  turns). `Shortest` and `Signed` controllers are `unsupported` until one is verified. Each
  file commands every rotary joint its setup uses in its first rapid on the clearance surface
  (the joint may stand anywhere when the file starts), and no file unwinds at its end.
* **Rounding (M7).** In a `Simultaneous` block a rounded angle moves the tip by up to
  `ρ · 0.0005° · π/180` at distance ρ from the axis. The post checks, per move, that this, the
  linear rounding and the subdivision bound together stay within `linearize_tol`, and returns
  an error otherwise. **(D146)** `linearize_tol` stays the §6 value, 0.002 mm, with the
  decimals of §6. The linear rounding is half the grid diagonal, `√3/2 · 10^-dec` mm (0.00087
  at 3 decimals), so inch output (4 decimals, 0.0022) leaves no budget: a `Simultaneous` move
  with rotary motion in inch is an error that says to post in mm. In mm the budget runs out
  near ρ ≈ 130 mm, and such a move is an error naming ρ; close to that limit the subdivision
  is very fine. More decimals were rejected because every rotary controller would first have to
  be checked to read them, and a larger tolerance because it loosens a cut's accuracy for parts
  a hobby 4th axis rarely holds.
* **Feed (D67).** M6 writes no rotary feed: rotary joints move in rapids only.
  M7 writes a feed move with rotary motion in inverse time: `G93` before a run of such moves,
  `F = f / L` on every line (f: the IR's tip feed, L: the move's tip path length in the
  workpiece frame, so F is 1/min), `G94` again before any other feed move. F gets
  `decimals.feed_inverse` places (3); a move whose rounded F differs from the exact one by more
  than 0.5 % is split in two, which doubles F. A dialect without verified `G93` returns an
  error for such a move. Linking lowers a feed whose joint rates (from `kin`) pass a joint's
  `max_feed`, with `feed_limited` (§3), and the post checks the rates of what it writes,
  rounding F to the grid value at or below a limit where the nearest one would pass it.

**What the oracle has to judge (M6, M7).** [oracle.md](oracle.md) is the owner's and decides
how; these are the generator's needs, each an oracle-only package that lands before the
generator it judges (D33):

* its own forward kinematics for one rotary joint, rotary moves subdivided in joint space as
  the controller interpolates them (oracle.md §2, step 1b), the rotary range in `envelope`;
* a tri-dexel stock behind `StockModel` for box and cylinder stock and any tool axis, agreeing
  with the heightmap on the 3-axis corpus within bounds the owner sets, with its target,
  leftover and coverage comparison (per face of an indexed part), snapshots and playback;
* the exact part check and the fixture check at any pose: workpiece-frame fixtures turn with
  the part, machine-frame ones (the unit's body, D44) do not;
* rapids on a cylinder: a rapid that turns a rotary joint or crosses the part with any point
  of the tool inside the clearance cylinder is a `block` finding at its line;
* shank and holder: the holder stack of the tool data as a solid of revolution above the
  stickout, against stock, part and fixtures at every pose; on table setups too, on the
  heightmap, in its own package after the rotary one (D118: golden rule 1, a holder wider than
  the shank is checked on every setup; its own package because it changes corpus verdicts,
  each reviewed);
* M7: the swept volume of a move whose tool axis turns, the rotary feed limits, the tip speed
  of every move (inverse time included) and the reconstructed pose path in its result, which
  engine tests compare with the IR (the oracle never reads the IR);
* M7 (D174): judging is correct for tool axes that do not cross the joint's axis and for cuts
  past it, with the whole cutter, shank and holder (reasons: there the sweep of a turn is not
  the cutter's profile turned about the axis, the tip's centre is not the cutter's point
  nearest the axis, and the cutter's side cuts while the axis turns); removal on either side
  of the joint's axis at an index position is attributed to the face it belongs to; and a tip
  speed that may fall to zero inside a legal move (D156, M7.23);
* M7 (D174): the reference's walls of a wrapped removal for each `walls` value (below), and
  whether a program that cuts the part free of its held end, or leaves less than a limit of
  material connecting it, is a finding of its own kind: neither is a gouge or a leftover.

**Which model judges (D68).** A setup with table workholding is judged on the heightmap as in
v1 (a thread mill's moves on the tri-dexel stock, D90), a rotary setup on the tri-dexel stock.
The owner's direction: every setup, whatever its workholding, moves to the tri-dexel stock once
that stock is verified against the heightmap and performs comparably: its run time matches or
comes close to the heightmap's (D93, M6.20). Simulate draws the stock the oracle judged on, the
tri-dexel one included, so a milled thread shows (D92). The tri-dexel cell size, its caps, the severity of a holder or shank
finding and the tolerances of the comparison are the owner's, decided in the oracle packages
M5.47 and M6.7–M6.10 as every tolerance is (D33).

**Wrapped 2.5D (M7, D69).** `tool_axis: { "wrapped": { "joint": "A" } }`
lays the drawing on the cylinder of the wrap radius `r_w` about the joint's axis (the
optional `radius`, else the radius of cylinder stock lying on that axis within
`job::rotary::ON_AXIS_TOL` at both ends): the drawing's first coordinate runs along the
axis, the second is arc length at `r_w`, heights are radial distances from that cylinder.
The joint is the setup's rotary workholding joint; profile, pocket, drill, engrave and the
laser's operations wrap, the other kinds are `unsupported_axis_mode`.

* **The map (D145).** The drawing's point `(x, σ)` at height `h` (radial, negative below the
  surface) lies at `O + x·u + (r_w + h)·R_u(−σ/r_w)·Ẑ`: `O` is the WCS origin, on the axis (D63),
  `u` the joint's unit direction from the machine with its sign, `R_u(θ)` the turn by θ about
  `u`. So `σ = 0` is the top (+Z), and the point at `σ` is under the tool when the joint stands
  at `a = σ/r_w` rad, kin's convention for a part-side joint (tool axis `R_u(−a)·Ẑ`). Seen from
  outside, the drawing is never mirrored whatever the sign of `u`. A joint not perpendicular to
  Z cannot hold the tool radial and is `unsupported_axis_mode`. The strategies (M7.13) and the
  reference (M7.7) read this one map; a fixed frame independent of `u` was rejected because it
  mirrors the drawing against the joint's motion on an RS274 part-side A.

* The 2D strategies plan on the unrolled plane, and the result is mapped to poses with the
  tool axis through and perpendicular to the rotary axis. A wall is therefore parallel to the
  tool axis at the angle where it was cut, not radial. A slot one tool wide keeps its width
  at every depth. A slot of width `w` along the axis cut with a tool of radius `R < w/2`
  does not: each wall leans by `(w/2 − R)/r_w` radians from the slot's mid-plane, so the slot
  narrows with depth (6 mm wide and 2 mm deep at `r_w` = 20 mm with a Ø3 tool: 0.30 mm).
* **Walls (D174; planned, M7.31, M7.35).** `walls: tool | parallel | radial` (optional, default `tool`; additive,
  D27) names the wall a wrapped profile or pocket cuts along an edge. `tool` is the wall
  above. `parallel` keeps the joint at the angle of the feature's centre and reaches the
  walls with the linear axis across the joint (Y for A about X), so the walls of a slot along
  the axis are parallel to each other at every depth; it is an indexed cut at that angle with
  the wrapped drawing as its drawing. `radial` takes the joint's angle from the drawing's
  point and shifts the tool by its radius along the edge's normal in the tangent plane; the
  shift's part around the axis is a travel of that same linear axis, and the wall contains
  the radial line through the edge: exact for an edge along the axis or around it, and within
  a declared error for an oblique one, whose wall twists with depth. Both need that linear
  axis to reach across the joint's axis by the shift, which the post's envelope check holds.
  Reason: the `tool` wall is neither of the two a drawing usually means, a keyway's or a
  spline's and roller groove's.
* **The seam and curves that run all the way round (D174; planned, M7.27–M7.30).** The cylinder is the unrolled
  plane taken modulo the circumference `P = 2π·r_w`. Curves whose ends coincide modulo `P`
  are one curve, so a region drawn split at the seam is one region. A closed curve on the
  cylinder either bounds a patch (it unrolls to a closed curve, wherever the seam falls) or
  runs once round the axis (it unrolls to an open curve whose ends differ by `P`: a periodic
  curve). A region that runs all the way round lies between two periodic curves: a ring
  groove, a cam track. A periodic curve has no inside; the side a profile cuts is named along
  the axis. The planar offset runs on three periods of the drawing and its middle period is
  kept, so no offset algorithm of the cylinder's own is needed. Each pass along a periodic
  curve turns the joint one whole turn the same way; on a `Continuous` joint (D66) the passes
  of one depth join into one helix, on a limited joint they alternate. A region that spans
  more than `P` is an error.
* **Depth (D174; planned, M7.25, M7.26).** A wrapped profile, pocket or engraving keeps its floor at least
  `min_core` from the joint's axis (an optional field of the operation, mm, whose default
  the owner decides in M7.25; additive, D27), and a floor nearer is an error naming it: at the
  axis the unrolled plane ends, and a turn of the joint with the cutter there parts the
  workpiece. A wrapped drill moves along its tool axis only, with the joint still, so its
  depth is measured along the tool and may pass the axis and leave the far side (a cross
  hole through the diameter); it is not held to `min_core`.
* On the unrolled plane the cutter's footprint is not a circle: across the axis a cutter of
  radius `R` covers `r·asin(R/r)` of arc length at the radius `r` it cuts at, instead of `R`.
  The strategies plan with the circle and return an error when the difference,
  `r·asin(R/r) − R` (about `R³/(6·r²)`), exceeds 0.005 mm, naming the largest tool that fits.
  **(D175)** The difference is judged at the smallest radius the cut reaches, `r = r_w + h`
  for the lowest height `h` of its chains, not at `r_w`: it grows as `r` shrinks, so this is
  the stricter of the two, by about `(r_w/r)²` (at `r_w` = 20 mm a cut 5 mm deep takes a tool
  up to Ø3.77 instead of Ø4.57). Reason: an edge met below the wrap cylinder (a pocket inside
  a pocket) has its wall error at the radius where it is met, and one rule that holds at
  every depth is simpler to state and to verify than one per edge. Judging at `r_w` was
  rejected because it is right only for edges that start at the surface. A drill moves along
  its tool axis only and is not held to it.
* What a wrapped job without `verify_part` is verified against is the reference's (D36, an
  oracle path): the cylinder minus the wrapped removals with such walls.
* **The floor (D144)** of a wrapped removal at depth `d` is the cylinder `ρ = r_w − d`, and
  depth is measured radially against it. A flat end mill on passes along the axis leaves a
  chord, shallower by up to `√(ρ² + R²) − ρ` at the pass edge (Ø6 at ρ = 18 mm: 0.25 mm), with
  ridges of about `s²/(8ρ)` between passes; that shortfall is leftover, never a gouge, and the
  strategy clears it. The reference cannot model the chord floor because the pass direction is
  the strategy's (D33), and a band accepting either floor would hide a 0.25 mm shortfall.
* A straight unrolled move at one depth is a helix about the rotary axis with the tool axis
  turning with it. The IR writes it as an arc about that axis whose `to.axis` is the start
  axis turned by the arc's angle (§4, invariant 3 extended to `Simultaneous` blocks); the post
  writes such an arc about a part-side joint's axis as one line with a linear and a rotary
  word, which the controller's joint interpolation follows exactly, and chords it otherwise.

**`Simultaneous` (M7).** The strategy output gains a chain type with a `Pose` and joint hints
per point (§3, "Fixed-axis by design"); `policy` names how the axis is chosen (the policies
are listed after this paragraph). Rotary roughing and finishing drop the cutter along radial lines, so the
drop-cutter takes any axis (§3). They are the operation kinds `rotary_rough` (radial levels
from cylinder stock, `stepover` a fraction of the diameter) and `rotary_finish` (`stepover`
in mm), each with `passes: around | along`; they take the `simultaneous` axis and it takes
nothing else. Their pose chains start on the surface, finishing's under the stock's largest
distance from the axis and roughing's on their level, each with `material_above` (how far the
material before it stands above the first point along the tool axis), so linking enters them
along the tool axis (a rapid to its standoff, a plunge at the plunge feed, refused for a tool
that cannot plunge); they end with a radial move out to that distance. A part reaching beyond
the stock is an error. With no in-process material read for a turning tool axis, both take
the material before them as that whole cylinder, which the shank and holder stay outside
(`crates/strategy/src/rotary_finish/`, `crates/strategy/src/rotary_rough/`).

* **Policies (D174; `offset` and `lean` planned in M7.31 and M7.33, `accessible` in M7.41–M7.45).** A machine with one rotary joint across its spindle has one free
  orientation: the tool axis may be any direction perpendicular to the joint, wherever the
  tip is, and a tilt along the joint is unreachable (`kin`'s `Unreachable`). A tool axis that
  passes the joint's axis at the signed distance `d` and one that leans by the angle `β`
  from the radial line through its tip are the same thing, `d = ρ·sin β`; the linear axis
  across the joint carries `d`, and it and the tool axis's own linear axis move with the
  joint whenever `d` or the tip's height changes. The policies, all additive (D27):
  * `radial`: `d = 0`, the default. The only policy that needs no travel across the joint and
    no accessibility computation, and whose passes around the axis at one depth are single
    exact machine moves.
  * `offset { d }` (mm): a constant `d`. A pass at a constant height is still one exact
    helix. The tip cannot come nearer the axis than `|d|`, and as ρ nears `|d|` the lean
    turns without bound per millimetre of ρ, so a tip at `ρ < 2·|d|` is an error (there the
    lean passes 30°). With `|d|` above the cutter's radius `R` a flat cutter reaches the
    floor radius `ρ_f` at the height `z = √(ρ_f² − (|d| − R)²)`.
  * `lean { angle }` (degrees from radial, signed): a constant `β`, so `d` follows ρ.
  * `accessible { prefer: radial | normal, max_lean, max_contact, margin }` (degrees): the
    axis is chosen per point from the directions that reach it. At a surface point with
    normal `n` those are, first, the directions within `max_contact` of `n`: with `n_⊥` the
    part of `n` across the joint and `θ_n` its direction, `|θ − θ_n| ≤ acos(cos(max_contact)
    / |n_⊥|)`, none where `|n_⊥| < cos(max_contact)`; second, within `max_lean` of radial;
    third, those at which the cutter, shank and holder dropped along them are free of the
    part, the fixtures and the generator's carried material, tested at a fixed set of
    angles. The axis is the preferred direction held inside that band less `margin`, then
    smoothed along the pass by a fixed number of averaging sweeps that never leave the
    band, within the joint's rate at the pass's feed, and without reversing the joint
    inside a pass where the band allows. Where the band is empty the chain ends, and the
    area is the warning `unreachable` with its reason (contact, lean limit or collision);
    `lean_limited` names where `max_lean` held the axis. Nothing is chosen at random (§10).
  A wall or a region that needs its own axis is its own operation with a selection; there is
  no per-region field. `rotary_finish` takes every policy; `rotary_rough` takes `radial`
  only, because an offset flat cutter's floor on a pass around the axis rises toward the
  walls by about `d²/(2z)` and gains nothing on radial levels. A part with places no radial
  tool reaches is roughed at index angles chosen as a cover of the same bands, with the
  carried material (above). Reasons: a part whose faces look toward the axis, or lie behind
  a neighbouring branch, has no radial access there, and a thin section on the axis meets a
  radial tool far from the tool's tip over most of its outline; a random or per-point choice
  without smoothing was rejected because it leaves marks and is not deterministic.
* **What stays as it is for every policy.** The joint's angle of a pose comes from its axis
  alone, the deviation bound below holds with ρ the tip's own distance from the joint's
  axis, the tool axis of a joint-linear move is exact, inverse time's `F = f / L` uses the
  tip's true path, and the clearance cylinder's rule is stated in the height along the tool
  axis, so it holds at any `d`. What changes is that the linear axes travel much further
  than the tip does in the part, so `feed_limited` acts on ordinary moves.
* **A core around the axis (planned, M7.25).** `rotary_finish` and `rotary_rough` keep the tip at least
  `min_core` from the joint's axis (as for wrapped work, above) under `radial` and `lean`,
  and return an error below it: a pass around the axis there parts the workpiece, and a move
  that turns the joint with the tip on the axis has no tip travel for inverse time to divide
  by.

* **Joint-space subdivision.** The controller interpolates joints linearly. For one rotary
  joint the written path leaves the IR's line by at most `(Δa²·ρ + 2·Δa·|Δx|)/8` (Δa: the
  joint's turn in radians, ρ: the largest distance of the move's tip from the axis, Δx: the
  move's linear travel). The post splits a move into the fewest equal parts for which this
  bound and the rounding stay within `linearize_tol`: a count from a closed form, never a
  search (§10). Every written end point is the `ik` of a point of the IR path, so a part's
  linear travel is bounded by the IR's travel plus the turn at ρ (`Δx ≤ |Δp| + Δa·ρ`), and an
  arc's parts add their chords' sagitta. The rounding is the written grid's: half its diagonal
  for X, Y and Z, and the angle's half step at ρ; the parts get what is left of
  `linearize_tol` (the dialect table's), and a move with nothing left is an error, as is every
  move that turns the joint in inch output (4 decimals: 0.0022 mm of linear rounding; D146,
  open).
* Hints carry the unwrapped angle, so a path that winds around the part keeps its turn count.
* **Linking pose chains** (`linking::pose`) writes the `Simultaneous` block in the workpiece
  frame, every move checked on the machine's chain as it is built. A chain is entered down
  its tool axis from the cylinder's tangent height: a rapid to the standoff above the material
  the chain reports over its entry, then a plunge (from the cylinder when it reports none).
  Ramps and helices are `unsupported`. A link runs at the tangent height as an arc about the
  joint's line: the joint and the linear axis along the line move together, and the post
  writes it as one line. The link's end carries the joint's angle as a hint. A wrapped
  operation's line leads continue the chain on the unrolled plane, as helices; lead arcs stay
  `unsupported` until linking chords them (D147, below). Feeds are lowered to the joints'
  rates with `feed_limited`.
* **Leads on pose chains (D147).** Linking lays a pose chain's leads out on the unrolled plane,
  within the room the chain reports. A lead arc there is no single machine move once wrapped,
  so linking chords it into joint-linear lines within the dialect's `linearize_tol`, the
  budget every other joint-linear approximation uses. The oracle's arc chord limit was rejected
  because the generator does not take the oracle's tolerances (D33).
* A G2/G3 block never carries a rotary word (§7).

**Research first.** M6.1 and M7.1 collect, from controller documentation and papers only
(rule 5), the facts this section leaves to the dialects (rotary words, wrap, rapids, feed
units and `G93` on LinuxCNC, Smoothieware and grblHAL) and the sources of the tri-dexel
model, the swept volume of a turning cutter and wrapped machining, into the research
repository; what the design relies on is written into gcode.md. Smoothieware's behaviour is
checked on the owner's machine before its rotary post.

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
  `catch_unwind` (`pathcraft_mcp::invoke_guarded`; the release profile keeps
  `panic = "unwind"`). An escaped panic becomes `CommandError { code: "internal_panic" }`, and
  the session is not trusted afterwards: the MCP server and the desktop app clear it
  (`pathcraft_mcp::reset_after_panic`; §9, §9.1; the CLI runs one command per process). The open
  job and its undo history are kept (owner decision): edit commands swap in a new job only after
  the whole edit has succeeded, so a panic cannot leave it half-changed, and any G-code made
  from it still has to pass the oracle (rule 1); dropping it would only lose the user's unsaved
  work. Everything else (loaded parts, programs, caches) is cleared and loads again from its
  files. The `Host` writes output files atomically (temporary file, then rename) as a command's
  last step, so a panic can never leave partial G-code behind. wasm builds abort on panic, so
  the guard is a safety net only; the lints and input rules are the real defence.
  `tests::every_command_survives_empty_and_garbage_params` runs every registry command with
  empty and garbage params and asserts an error, not a panic.
* A command stopped by its cancellation token returns `cancelled` (§9, "Cancellation"): no
  diagnostic is lost, because the command has changed and written nothing.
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
  (`engine/src/verified.rs`). Only a passing `Judged` hands one out, and only `verified::judge_threads`
  (a milling setup's files, with the threads its operations cut) and `verified::judge_laser` (a
  laser setup's files) make a `Judged`, each by running the
  oracle on the exact text it keeps, so the report always belongs to the text that goes out. A
  new G-code output (a UI export, an MCP tool) goes through `write_if_verified` and so needs a
  `Judged`. `Host::write` itself still takes plain bytes (`sim.render_png` writes images), so
  review keeps G-code away from it.
* **No network.** The app, the CLI and the MCP server make no network calls: no telemetry, no
  update check. `deny.toml` bans HTTP and network client crates (`reqwest`, `hyper`, `ureq`, …) in
  every PathCraft crate, and tokio, if a front end ever uses it, runs without its `net`
  feature, so a slip fails CI. An update check would be a separate, opt-in owner decision.
  The one listener is the desktop app's control channel (§9, [control-protocol.md](control-protocol.md)):
  off unless `--control` is given, bound to 127.0.0.1 only, token first, `std::net` only.
  The file dialog's D-Bus call to the desktop portal (Linux) is a local session-bus message, not
  a network connection.
* **System libraries of the desktop app** are loaded at run time, never linked at build time:
  libwayland (winit, `wayland-dlopen`) and libdbus (rfd's desktop portal backend), so
  building the app needs no system library, no pkg-config and no C toolchain beyond
  wayland-backend's one small C file. GTK (rfd's `gtk3` backend: LGPL, linked at build time) is
  not used; a missing libdbus or portal makes the dialog fall back to `zenity`, and a dialog
  that cannot be shown at all is an error in the UI, with drag-and-drop still open (§9.1).
* **Crash reports** are written locally only: error, stack trace, PathCraft version and platform.
  They contain no part data or file contents, and paths are reduced to file names. The user
  decides whether to attach one to an issue. The CLI (and with it the MCP server) and the
  desktop app install a panic hook that records the panic on its thread; the guard
  (`pathcraft_mcp::invoke_guarded`) writes one report per caught panic to
  `$PATHCRAFT_CRASH_DIR`, else `pathcraft-crash` in the temporary directory, as
  `crash-<pid>-<n>.txt`, and the `internal_panic` message names it. Command params never reach
  the report.
