# PathCraft roadmap

**Stage: pre-alpha (Phase 1)** since 2026-10-27 (D37): every M0 exit criterion passes in CI · next: alpha at the end of M1 ([stages](docs/roadmap.md#stages)) · M1 under way: 17 of 18 packages in · M2: all 8 packages in, its exit criteria wait for the full CI run on `main` (D46) and the reference-GPU frame rate · M2b: 7 of 24 packages in (UI usability, ahead of the open M3 packages) · M3 under way: 12 of 14 packages in

> **Last reviewed:** 2026-10-28 (M2 close)

PathCraft turns parts (STL, STEP, DXF/SVG) into G-code that an independent simulator has verified
against part and stock; a program that fails verification is never written out. v1.0 machines in
3 axes; the 4th axis follows. This page is the summary. The detail is in:

- [`docs/roadmap.md`](docs/roadmap.md): milestones M0–M7, work packages, exit criteria, "Blocked by" lines, the "Open" list
- [`docs/roadmap.md#stages`](docs/roadmap.md#stages): what each stage (plan, pre-alpha, alpha, beta, 1.0) requires
- [`docs/architecture.md`](docs/architecture.md): how it is built
- [`docs/oracle.md`](docs/oracle.md): the verifier every program must pass (owner-owned)
- [`docs/gcode.md`](docs/gcode.md): the safe G-code subset, controller hazards and the parser specification
- [`AGENTS.md`](AGENTS.md): the rules for everyone who changes the repository

## Headline numbers

| Number | Value | Kind |
|---|---|---|
| Code | M0 complete (12 packages): workspace and CI gates, STL import, job/IR/machine formats, facing, GRBL post, G-code reader, oracle for flat cutters, engine, CLI with `run`/`verify`/`render`, MCP server, 5-part corpus. M1: 17 of 18 packages: 2D geometry and offsets, DXF/SVG import, profile, pocket, drilling, ordering, entries and leads, unreachable-material warnings, 2D verification parts and the `pathcraft-reference` crate, the M1 oracle (arcs and helices, `KeepOut` fixtures, achievable surface, G61), arc output (G2/G3) and the LinuxCNC post, 16-part corpus. M2 complete (8 packages): the desktop app shell (eframe on wgpu, the D42 layout skeleton, guarded command dispatch, a headless UI test harness; M2.1), job editing commands with undo and redo (M2.2), the D42 layout filled: ribbon and strip, Setup and Geometry & operations tabs, editors for facing, profile, pocket, drill, parts and the tool library, manual Calculate with out-of-date marking (M2.3), and the control channel for agents (`--control <port>`: run a command, read UI state, screenshot; an offscreen snapshot example; M2.7), and the 3D view of part, stock and toolpath by move class with the `view.scene` command (M2.4; 1 M segments at 31–33 fps at fit-to-part on a software renderer, the reference-GPU figure not measured yet), and the bottom panel (Verify with click-to-locate and acknowledged warnings, G-code, Commands), the status bar and the locked-until-verified export (M2.5), and simulation playback from the oracle's stock model with the `sim.stock` command, the G-code tab following it (M2.6: the stock after any step is the oracle's own, 0.8–5.9 s per step on the corpus until the oracle offers it in one pass), and the scripted UI tests: the pocket job built in the UI exports the CLI's bytes, and every UI action is a registry command, replayable in a fresh engine (M2.8). M2b: 7 of 24 packages: the visual style, one theme module (palette, spacing, a text hierarchy; buttons filled and raised with a teal accent for a group's main action, fields sunk with their label and unit), an icon set drawn in code, and the left panel, inspector and tool library in titled groups (M2b.1), and the ribbon in labelled groups: each group's main action a large button, the rest small ones stacked beside it, one entry point per tab, tooltips naming the action, what it does, why it is disabled and its registry commands, Play back on the Simulation tab, the strip in a frame of its own, groups that wrap whole in a narrow window, icons for the three 3D operations (M2b.2), and the Messages tab in the bottom panel, every error, warning and note of the actions with a plain-language explanation of its code from one table in the engine (108 codes, tested to cover every code defined in the source), click to locate an editor field, a part, a G-code line, a point or the Verify tab, a count badge and a toast, and a tested rule for what clears a message (M2b.3), and editors with their essential fields first and the rest under a collapsed Advanced section, every field with its unit, a hint and a tooltip, the defaults it stands for shown, a new operation's feeds from its tool's preset for the stock material (never made up), and every value checked with `job.validate` and marked beside its field before anything is sent (M2b.4, the 3D operations of M3.10 included; a table of 28 values and one of 12 for the 3D operations are marked exactly as the validator judges them), and files: native open and save dialogs (rfd; on Linux the XDG desktop portal, libdbus loaded at run time, no GTK), drag-and-drop of job and part files onto the window, recent files kept in the user's configuration directory, and a start screen with New, Open, Import, the recent files and the corpus examples, every file action still a registry command and its errors in the Messages tab (M2b.5), and selection in the 3D view: hover highlights and a click picks a part (a ray through its BVH), a contour of a drawing or a toolpath segment (within 6 pixels on screen; 0.6 ms over a million segments in a debug build), shown in the inspector and the left panel; picked contours become an operation's geometry selection in one `op.update`, and a picked segment opens its G-code line (M2b.6), and the 3D view shows what exists: an imported part before any setup (in the job frame), a setup's stock and its coordinate origin (the WCS register with X, Y and Z arrows along the workpiece frame's axes) before any operation, from `view.scene`, which now answers for both, and empty states on the canvas that say what to do next with the button for it (import the part, add a setup, choose an operation, calculate, show the findings), each running what its ribbon counterpart runs, in place of the info lines and the red `no_setup` (M2b.10). M3: 12 of 14 packages: arcs through `Chain`, so profiles and pockets cut the drawing's arcs as G2/G3 instead of chords (M3.1; the corpus programs with arcs are up to 12 times shorter, 06-profile-plate 556 → 52 lines), ball and bull-nose end mills (profile functions, validation, job schema, the tool editor; facing, profile, pocket and drill refuse them; M3.2), the oracle for them: golden-section sweep, the exact part check, the achievable surface and the measured scallop `scallop_mm`, within the analytic band on the hemisphere R25 (M3.3), and 3MF import: the core model's mesh objects with their build transforms and units, also in the browser build (M3.4), STEP import: truck reads the file and builds the B-rep, PathCraft checks it against its own reading, tessellates every face itself within 0.01 mm and validates every mesh (M3.5, M3.13; native builds only; 31 of the 33 NIST corpus files import, against 9 with truck's tessellation; the other two are errors, D52), the BVH and drop-cutter core for flat, ball and bull-nose cutters: vertex, edge and facet contact, within 10⁻⁷ mm of a dense-sampling reference on 10⁴ random points over five meshes (M3.6), the Z-level roughing strategy: the part sliced at the levels, each level's stock outline minus the part's projection from there up pocketed with the allowance, floors at their own level, unreachable material reported (M3.9; a hemisphere on a block passes the oracle with 0 gouges and 0.301 mm least leftover at allowance 0.3), the waterline strategy: the loops of the cutter-location surface at each level from a CL-net, every move between two loop vertices certified clear of the part with the check cutter, all three cutters, allowance, climb or conventional, flat-area levels, lead-in room, an exit up the axis (M3.8; on the hemisphere R25 the loops of a ball R3 and a flat end mill lie within 0.002 mm of the analytic circles at 10 levels, the hemisphere on a block passes the oracle with 0 gouges with each cutter), and drop-cutter raster finishing for flat, ball and bull-nose cutters, every move kept above the part within 0.002 mm (M3.7; on the hemisphere's top patch the oracle measures the scallop inside its band), and their operation kinds `zlevel`, `waterline` and `dropcutter` in the job (a raster's stepover in mm, the clearing ones' a fraction), planned by `job.run` on the part's mesh in the workpiece frame, the slope limit of D53 (a cutter position belongs to a slope range when its footprint covers a facet in it, so raster and waterline overlap at the dividing slope), the scallop each operation declares to the oracle, feeds of steep moves lowered to the machine's axis and plunge limits with an info, and the UI's editors (M3.10; the steep-and-shallow job of D53 on the hemisphere R25, ball R3, raster stepover 1.0 mm up to 45° and waterline step 1.0 mm from 45°, passes the oracle with 0 gouges at 89.7 % coverage within scallop_max + tol, short of the criterion's 99 % on the steep flanks with the leftover measured along the tool axis, M3.11's to measure again), and the oracle's finishing leftover measured normal to the part's surface for coverage and the scallop, gouges and safety checks still along the axis (M3.14, D54; a ball R3 cusp of 0.042 mm measures 0.038–0.042 mm at 100 % coverage on planes from 0° to 75°, where along Z it counted up to 0.162 mm). `cargo xtask ci` passes; 883 tests. Per package: the Done column in [roadmap.md](docs/roadmap.md) | measured |
| Remaining to **v1.0** (M1–M5, 3-axis) | **~422 agent-hours** | estimated: the open M1 package (M1.18, Smoothieware post: 2 h) plus the open M2–M5 estimates, M2b included; so far estimates run 5–8× high ([roadmap.md](docs/roadmap.md), D39) |
| Remaining to **4th axis** (M6–M7) | **~290 agent-hours** (±100 %) | estimated |
| Corpus | **16 parts pass**: 0 gouges, 0 rapid or limit errors; coverage 100 % on every part (the tabs of 15-plate-two-tools excused, D47) | measured, `cargo xtask verify-corpus` |
| Owner questions open | **0** | counted from the issue tracker |

Corpus numbers are measured by the oracle (`cargo xtask verify-corpus`), never estimated.

## Milestones

| Milestone | Scope | Estimate | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code parser, heightmap oracle, CLI, MCP | ≈ 78 h | — |
| M1 | 2.5D core: profile, pocket, zigzag, drilling, entries, ordering, DXF/SVG, LinuxCNC and Smoothieware posts | ≈ 168 h | — |
| M2 | Desktop UI v1 | ≈ 120 h | — |
| M2b | UI usability: visual style, grouped ribbon, a Messages tab, shorter editors, file dialogs and drag-and-drop, 3D selection; the UI/UX review's 17 packages (layout, messages, verification, the job tree, placement, shortcuts, accessibility) and a persistent tool library | ≈ 238 h | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | ≈ 184 h | — |
| M4 | Adaptive clearing (Stage A) and rest machining | ≈ 150 h | — |
| M5 | v1.0 release: all v1 controllers, machine library, engraving, installers | ≈ 102 h | — |
| M6 | Indexed 4th axis (3+1) | ≈ 130 h | — |
| M7 | Wrapped and simultaneous 4th axis | ≈ 160 h | — |

## Waiting on the owner

Agent time is not what limits progress; these items are (D39). In order:

1. The Smoothieware hardware check (I/J mode, preamble words, firmware build, arc-radius check;
   architecture §6), before the Smoothieware post (M1.18). The GRBL arcs and the LinuxCNC post
   have landed (M1.13).
2. Add your research notes to `p3rd1x/pathcraft-research` (D34), into the scaffold its README
   describes.
3. At the end of M1: cut at least 3 corpus 2.5D parts on the Smoothieware machine for alpha
   ([stages](docs/roadmap.md#stages)).
4. The M2 frame-rate criterion on the reference GPU: `view3d_bench` on the development machine
   (docs/roadmap.md, "Open"); and reinstating the full CI (D46), without which no exit
   criterion of M1 or M2 is ticked.
5. M2b: the walkthrough sign-off that closes M2b, after the UI/UX packages (M2b.8–M2b.25).
6. M3.14 (#104, D54): the four points the oracle session put to you on #102: whether the
   normal measure applies to every program (it does now; 2D jobs are unchanged), whether a
   finding's excess stays along Z, the facet slope against the exact 3D distance, and the
   achievable surface's band on slopes (up to 0.035 mm normal).
7. Open pull requests waiting for review or merge.
