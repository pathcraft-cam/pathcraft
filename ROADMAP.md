# PathCraft roadmap

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

**Stage: pre-alpha (Phase 1)** since 2026-10-27 (D37): every M0 exit criterion passes in CI.
Next: **alpha** at the end of M1 ([stages](docs/roadmap.md#stages)).

PathCraft turns parts (STL, 3MF, STEP, DXF/SVG) into G-code that an independent simulator has
verified against part and stock; a program that fails verification is never written out. v1.0
(M0–M5) machines in 3 axes; the 4th axis follows in M6 and M7. The milestones, their packages,
estimates and exit criteria are in [docs/roadmap.md](docs/roadmap.md).

## Progress

Package progress is not typed into the docs. `cargo xtask roadmap` derives it: per milestone the
packages done (a ✓ in the Done column of docs/roadmap.md, or a merged pull request), the open ones
and their hours, and the hours left to v1.0 (M1–M5) and to the 4th axis (M6–M7). Estimates are
agent-hours and so far run 5–8× high (D39). What each package changed is in its pull request.

| Number | Value |
|---|---|
| Corpus | **37 parts pass** the oracle on their machine's dialect, and their 70 runs on the other dialects of the build (4 laser runs skipped: those dialects write no laser work): 0 gouges, 0 rapid or limit errors. Coverage is 100 % on 32 parts (the tabs of 15-plate-two-tools excused, D47) and the laser coverage 100 % on 35-laser-tag and 37-laser-dome; 25-adaptive-sharp covers 99.87 %, 20-freeform (Z-level roughing at an allowance) 55.9 % and 21-nest-sheet 17.3 %, each at or above its floor. Measured by `cargo xtask verify-corpus`, never estimated |
| STEP corpus | **33 of 34** files import (the 33 NIST files and the owner's Advent wreath body; floor 33); the other one, a tessellated model without a B-rep solid, fails with an import error. Measured by `cargo xtask step-corpus` (D50) |
| Owner questions open | **0** |

## Milestones

A milestone's State changes only at a milestone boundary, in the pull request that finishes its
last package (D40); `cargo xtask docs` checks that a milestone marked complete or packages done
has every package done.

| Milestone | Scope | State | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code reader, heightmap oracle, CLI, MCP | complete | — |
| M1 | 2.5D core: profile, pocket, drilling, entries, ordering, DXF/SVG, LinuxCNC and Smoothieware posts | under way | — |
| M2 | Desktop UI v1 | complete | — |
| M2b | UI usability, taken before the open M3 packages | packages done; closes with the owner's walkthrough sign-off | — |
| M2c | UI review 2: names, stock by size, job tree structure and dragging, preferences, inch display, selection filter | packages done; closes with the owner's walkthrough sign-off | — |
| M2d | UI review 3: geometry selection mode, quieter ribbon and inspector, operations switched on in the tree, tool library files | packages done; closes with the owner's walkthrough sign-off | — |
| M2e | Simulation playback review: the stock advanced from where it is, machine-time speeds, a stable bar; part transforms: move, turn, mirror, scale and lay flat as commands, ribbon buttons and a 3D view mode; long commands off the UI thread with Cancel, and faster Calculate | packages done; closes with the owner's walkthrough sign-off | — |
| M2f | One role per UI area (D62): a ribbon of tools without the job's state, deletion and a Job node in the job tree, an inspector of the selected element, context menus | packages done; closes with the owner's walkthrough sign-off | — |
| M2g | UI review 4 (D77): the eye only hides, precise out-of-date, bins shown, inspector reset and close, selection on the body, lay flat on hull facets, keep-down links, one program bar, the view cube, a part's pose with an anchor (D87) | packages done; closes with the owner's walkthrough sign-off | — |
| M2h | UI review 5: material kind optional, feeds from the tool, the cylinder in the setup form and *Fit to part*, lay flat on every planar face, *Align with stock*, toolpath display in the job tree, waterline on faces and by region, `retract: minimum` | packages done; closes with the owner's walkthrough sign-off | — |
| M2i | UI review 6: *Close job*, the colour key as the toolpath switch, the tool library as the one source of a job's tools (D119), several libraries, the library window with its drawing, preferences in groups that never change a program (D120), autosave, the defaults of new operations and jobs | packages done; closes with the owner's walkthrough sign-off | — |
| M2j | Machining picked faces: pocket, profile with tabs and chamfer from the faces of a 3D part picked in the 3D view, and a chamfer from its picked edges, for the owner's tealight star | under way | — |
| M2k | Send to machine (the verified program opened in the user's own sender, D148) and triangular tabs (D149) | under way | — |
| M2l | The owner's review of the examples and the usability review: examples that load, the 1280×800 layout, progress, stock for drawings, fixtures, simulation, located diagnostics, links within a level | under way | — |
| M2m | The owner's ruler: raster on picked faces, slope regions by contact, the projected laser made in the app and its focus verified, laser travel near the work, scrap outside a cut-out | under way | — |
| M2n | The app reaches the job format: a machine editor, engraved text, a part's file replaced, the tool holder, floor clearing that follows its carving, nesting keep-outs, ignored fields refused | under way | — |
| M2o | Two-sided parts and inlays from real drawings, for the owner's coaster: curves kept as arcs, the reference and the medial axis on real designs, a setup flipped onto the first side's result with its registration, an inlay below the stock top, the plug glued in and cut through, a cut-out's frame declared in one entry | not started | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | complete | — |
| M4 | Adaptive clearing (Stage A) and rest machining | under way | — |
| M5 | v1.0 release: v1 controllers, machine library, V-carving and inlays, nesting, laser engraving, thread milling, unsigned installers | under way | — |
| M6 | Indexed 4th axis (3+1) | under way | — |
| M7 | Wrapped and simultaneous 4th axis, wrapped laser engraving | under way | — |

## Waiting on the owner

Agent time is not what limits progress; these items are (D39). In order:

1. The hardware check on your Makera Z1 Pro (I/J mode, preamble words, firmware build, arc-radius
   check, and the arc chord error from the machine's own configuration; architecture §6),
   before the Makera dialect (M1.20). The kit is in `pathcraft-cam/pathcraft-research`,
   `hardware-checks/makera-z1/`. The stock Smoothieware post (M1.18) does not wait for it
   (D100).
2. Add your research notes to `pathcraft-cam/pathcraft-research` (D34), into the scaffold its README
   describes.
3. At the end of M1: cut at least 3 corpus 2.5D parts on the Makera Z1 Pro for alpha
   ([stages](docs/roadmap.md#stages)).
4. The walkthrough sign-offs that close M2b, M2c, M2d, M2e, M2f, M2g, M2h and M2i; all their packages
   are in. M2e's is on `17-hemisphere-r25`: the stock follows the tool, speeds 1× to 100× in machine time (the
   bar shows the speed reached where the stock cannot keep up), the bar's text still; Calculate
   and imports off the UI thread under the job tree's overlay, *Cancel* stopping them, and an
   edit planning only the operations it reaches; the *Arrange* group, *Lay flat* and *Move /
   turn* on a part. M2f's is of the areas (D62): the ribbon holds tools and no job state, the
   job tree deletes and has the Job node, the inspector shows the selected element, the status
   bar the job's state, and right clicks offer the context menus. M2g's is of the review's points
   (D77) on `17-hemisphere-r25`: the eye only hides and *In program* switches, out of date only
   where a plan changes, the bins, the inspector's *Reset all* and *Close*, the selection on the
   body, lay flat on hull facets, the keep-down links, the program bar, the view cube, and the
   part inspector's pose with its anchor. M2i's is of the review's points of 2026-12-13: *Close
   job*, the colour key as the toolpath switch, the library window with the tool drawing, a
   linked tool refreshed from its library with a notice and *Detach from library*, the job
   tree's *Tools* by library, the preferences' groups and search, autosave and recovery, and
   the defaults of new operations and jobs. M2h's is of the review's points of 2026-12-11: the
   optional material kind, feeds from the tool, the cylinder and *Fit to part*, lay flat on every
   planar face, *Align with stock*, the toolpath display in the job tree, waterline on faces and
   by region, and `retract: minimum` on `17-hemisphere-r25`. To judge in
   M2c's and M2d's: an editor field has no hint line under it, so an error that appears or
   disappears as the field is left moves the rows below it.
5. Decisions left by M2c and M2d:
   - whether `job.new` creates the job's first setup, which needs assumed values or an optional
     stock in the format; the UI asks for the stock and origin as the first step and names the
     setup `top`;
   - whether the format's `Setup.name` and `Operation.name`, which the UI does not show (the id
     is an item's one name), are removed (a format change);
   - the T number a library tool gets in a job where its own is taken: the next after the job's
     highest (as built) or the lowest free one.
6. M4: the logs of two machines' measured run times for the cycle-time criterion (M4.13).
7. M5:
    - whether the oracle gains the `drill` cutter kind's sweep (docs/roadmap.md, "Open");
    - how GRBL 1.1 is signed off without hardware (docs/roadmap.md, "Open"); FluidNC, v1.0's
      conditional controller (D88), is accepted on your ESP32 without a machine (M5.25, M5.26);
    - which further machines you want in the machine library (M5.27); it may name real
      products, as the Makera Z1 and Z1 Pro (D100);
    - the licence review of the objc2 crates and `dispatch` before a macOS package (M5.29), and
      where the docs site is hosted (M5.33).
8. Open pull requests waiting for review or merge.

## Code structure

The tech-debt review of 2026-11-18 names the five changes that would most lower the cost of
later work (a native front-end crate, shared strategy helpers, a typed command contract for the
UI, out-of-date states from the engine's keys, what each operation kind reads said once). They
are in [docs/roadmap.md, "Open"](docs/roadmap.md#open) under "Code structure", ordered as small
steps, with what the review saw and left out; none is a work package yet.

The other docs: [architecture](docs/architecture.md), the [oracle](docs/oracle.md) (owner-owned),
the [G-code subset](docs/gcode.md) and the rules in [AGENTS.md](AGENTS.md).
