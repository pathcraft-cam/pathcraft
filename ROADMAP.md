# PathCraft roadmap

> **Last reviewed:** 2026-11-03 (M2b close)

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
| Corpus | **16 parts pass** the oracle: 0 gouges, 0 rapid or limit errors; coverage 100 % on every part (the tabs of 15-plate-two-tools excused, D47). Measured by `cargo xtask verify-corpus`, never estimated |
| Owner questions open | **0** |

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
| M2c | UI review 2: names, stock by size, job tree structure and dragging, preferences, inch display, selection filter | under way | — |
| M2d | UI review 3: geometry selection mode, quieter ribbon and inspector, operations switched on in the tree, tool library files | under way | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | under way | — |
| M4 | Adaptive clearing (Stage A) and rest machining | not started | — |
| M5 | v1.0 release: v1 controllers, machine library, V-carving, nesting, laser engraving, unsigned installers | not started | — |
| M6 | Indexed 4th axis (3+1) | not started | — |
| M7 | Wrapped and simultaneous 4th axis, wrapped laser engraving | not started | — |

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
5. The walkthrough sign-off that closes M2b; all 24 of its packages are in.
6. D54 (#104): the four points the oracle session put to you on #102: whether the normal measure
   applies to every program (as implemented; 2D jobs are unchanged), whether a finding's excess
   stays along Z, the facet slope against the exact 3D distance, and the achievable surface's
   band on slopes (up to 0.035 mm normal).
7. Open pull requests waiting for review or merge.

The other docs: [architecture](docs/architecture.md), the [oracle](docs/oracle.md) (owner-owned),
the [G-code subset](docs/gcode.md) and the rules in [AGENTS.md](AGENTS.md).
