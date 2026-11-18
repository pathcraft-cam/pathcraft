# PathCraft roadmap

> **Last reviewed:** 2026-11-15 (M2f close)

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
| Corpus | **20 parts pass** the oracle: 0 gouges, 0 rapid or limit errors. Coverage is 100 % on the 16 2.5D parts (the tabs of 15-plate-two-tools excused, D47). The 4 3D parts are roughed with Z-level at a 0.3 mm allowance, so their coverage of the finished surface is a floor (30–99.9 %), not 100 %. Measured by `cargo xtask verify-corpus`, never estimated |
| STEP corpus | **32 of 33** NIST files import (floor 32); the other one, a tessellated model without a B-rep solid, fails with an import error. Measured by `cargo xtask step-corpus` (D50) |
| Owner questions open | **7**: D63, D64, D65, D66, D67, D68, D69 (M6/M7 design) |

## Milestones

A milestone's State changes only at a milestone boundary, in the pull request that finishes its
last package (D40); `cargo xtask docs` checks that a milestone marked complete or packages done
has every package done.

| Milestone | Scope | State | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code reader, heightmap oracle, CLI, MCP | complete | — |
| M1 | 2.5D core: profile, pocket, drilling, entries, ordering, DXF/SVG, LinuxCNC and Smoothieware posts | under way | — |
| M2 | Desktop UI v1 | packages done; the exit criteria wait for the full CI (D46) and the reference-GPU frame rate | — |
| M2b | UI usability, taken before the open M3 packages | packages done; closes with the owner's walkthrough sign-off | — |
| M2c | UI review 2: names, stock by size, job tree structure and dragging, preferences, inch display, selection filter | packages done; closes with the owner's walkthrough sign-off | — |
| M2d | UI review 3: geometry selection mode, quieter ribbon and inspector, operations switched on in the tree, tool library files | packages done; closes with the owner's walkthrough sign-off | — |
| M2e | Simulation playback review: the stock advanced from where it is, machine-time speeds, a stable bar; part transforms: move, turn, mirror, scale and lay flat as commands, ribbon buttons and a 3D view mode; long commands off the UI thread with Cancel, and faster Calculate | packages done; closes with the owner's walkthrough sign-off | — |
| M2f | One role per UI area (D62): a ribbon of tools without the job's state, deletion and a Job node in the job tree, an inspector of the selected element, context menus | packages done; closes with the owner's walkthrough sign-off | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | packages done; the exit criteria wait for the full CI (D46), the oracle's work cap (#189) and a corpus credential for CI | — |
| M4 | Adaptive clearing (Stage A) and rest machining | under way | — |
| M5 | v1.0 release: v1 controllers, machine library, V-carving, nesting, laser engraving, unsigned installers | not started | — |
| M6 | Indexed 4th axis (3+1) | not started | D63, D64, D65, D66, D67, D68 |
| M7 | Wrapped and simultaneous 4th axis, wrapped laser engraving | not started | D66, D67, D69 |

## Waiting on the owner

Agent time is not what limits progress; these items are (D39). In order:

1. The Smoothieware hardware check (I/J mode, preamble words, firmware build, arc-radius check;
   architecture §6), before the Smoothieware post (M1.18).
2. Add your research notes to `p3rd1x/pathcraft-research` (D34), into the scaffold its README
   describes.
3. At the end of M1: cut at least 3 corpus 2.5D parts on the Smoothieware machine for alpha
   ([stages](docs/roadmap.md#stages)).
4. The M2 frame-rate criterion on the reference GPU (`view3d_bench` on the development machine;
   docs/roadmap.md, "Open"), and reinstating the full CI (D46), without which no exit criterion
   of M1 or M2 is ticked.
5. The walkthrough sign-offs that close M2b, M2c, M2d, M2e and M2f; all their packages are in. M2e's
   is on `17-hemisphere-r25`: the stock follows the tool, speeds 1× to 100× in machine time (the
   bar shows the speed reached where the stock cannot keep up), the bar's text still; Calculate
   and imports off the UI thread under the job tree's overlay, *Cancel* stopping them, and an
   edit planning only the operations it reaches; the *Arrange* group, *Lay flat* and *Move /
   turn* on a part. M2f's is of the areas (D62): the ribbon holds tools and no job state, the
   job tree deletes and has the Job node, the inspector shows the selected element, the status
   bar the job's state, and right clicks offer the context menus. To judge in
   M2c's and M2d's: an editor field has no hint line under it, so an error that appears or
   disappears as the field is left moves the rows below it.
6. D54 (#104): the four points the oracle session put to you on #102: whether the normal measure
   applies to every program (as implemented; 2D jobs are unchanged), whether a finding's excess
   stays along Z, the facet slope against the exact 3D distance, and the achievable surface's
   band on slopes (up to 0.035 mm normal).
7. Decisions left by M2c and M2d:
   - whether `job.new` creates the job's first setup, which needs assumed values or an optional
     stock in the format; the UI asks for the stock and origin as the first step and names the
     setup `top`;
   - whether the format's `Setup.name` and `Operation.name`, which the UI does not show (the id
     is an item's one name), are removed (a format change);
   - the T number a library tool gets in a job where its own is taken: the next after the job's
     highest (as built) or the lowest free one.
8. M3's exit criteria; all its packages are in:
   - #189: on the hemisphere's steep-and-shallow job, the oracle counts the 7.8 % of the stock
     past its achievable-surface work cap (`PROFILE_WORK_CAP`) as uncovered, so coverage is
     92.2 %, short of 99 %. Only 0.06 % is uncovered otherwise. D72 (#253) asks for the cap,
     with measurements: the job needs 5.41·10⁹ evaluations, and with a cap of 8·10⁹ or more its
     coverage is 99.877 %;
   - #190: beside a wall the oracle reads a 0.05 mm strip of the allowance as leftover, up to the
     wall's height (floors of 5.0 and 16.0 mm on 18-stepped-bosses and 19-thin-wall);
   - a read-only credential for `p3rd1x/pathcraft-corpus` as a repository secret, so CI runs
     `step-corpus` (it reads "not run" without one);
   - oracle.md §5 lists the hemisphere, stepped bosses and thin wall as planned, leaves out
     20-freeform, and calls the STEP corpus fetch (M3.12) not built (oracle path).
9. M4: review its work packages (docs/roadmap.md); assign M4.1, the oracle's engagement metric,
   to the oracle-only session (D33), whose tolerance values are yours; and the logs of two
   machines' measured run times for the cycle-time criterion (M4.13).
10. M5: review its work packages (docs/roadmap.md), then:
    - assign the oracle-only session (D33) for M5.2 (V-bit, chamfer mill and engraver sweep),
      M5.11 (laser) and M5.22 (reader profiles of the conditional controllers); their tolerance
      values are yours, and whether the `drill` cutter kind's sweep joins M5.2;
    - which of grblHAL, Mach3/4 and FluidNC are in v1.0 (M5.23–M5.25), and how GRBL 1.1 is
      signed off without hardware (docs/roadmap.md, "Open");
    - sparrow, the nesting library (M5.16): the crates.io crate of that name is another
      program, so it would be a git dependency at a pinned revision, which needs your entry in
      `deny.toml`;
    - whether the machine library (M5.27) may name real products or holds generic machines only
      (rule 8), and which machines you want in it;
    - the licence review of the objc2 crates and `dispatch` before a macOS package (M5.29), and
      where the docs site is hosted while the repository is private (M5.33).
11. Open pull requests waiting for review or merge.

## Code structure

The tech-debt review of 2026-11-18 names the five changes that would most lower the cost of
later work (a native front-end crate, shared strategy helpers, a typed command contract for the
UI, out-of-date states from the engine's keys, what each operation kind reads said once). They
are in [docs/roadmap.md, "Open"](docs/roadmap.md#open) under "Code structure", ordered as small
steps, with what the review saw and left out; none is a work package yet.

The other docs: [architecture](docs/architecture.md), the [oracle](docs/oracle.md) (owner-owned),
the [G-code subset](docs/gcode.md) and the rules in [AGENTS.md](AGENTS.md).
