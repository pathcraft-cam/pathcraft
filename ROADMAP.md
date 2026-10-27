# PathCraft roadmap

**Stage: pre-alpha (Phase 1)** since 2026-10-27 (D37): every M0 exit criterion passes in CI · next: alpha at the end of M1 ([stages](docs/roadmap.md#stages)) · M1 under way: 14 of 17 packages in

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-27 · **Change:** minor (D36: M1.17 verification reference)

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
| Code | workspace skeleton, xtask gates, CI (M0.1); Vec3/Pose, STL import, flat cutter (M0.2); job, machine and IR formats with schemas (M0.3); facing strategy and linking (M0.4); G-code reader with joint-space events (M0.6); kinematics `fk`, `ik`, `unwrap` (M0.12); oracle for flat cutters: strict reading, static checks, heightmap, exact part check, report (M0.7, owner review pending); engine registry (M0.8; 8 commands now); CLI with the verified `job.run` pipeline, `render` (hillshade PNG of the oracle stock) and the panic guard with local crash reports (M0.9); GRBL post (M0.5); stdio MCP server, one tool per command, workspace roots (M0.10); 5 generated corpus parts with goldens, `verify-corpus` and floors, injected-fault and mutation tests (M0.11). Every M0 exit criterion has a test. M1: geom 2D curves with arcs, offsets and regions (M1.1, M1.2), DXF and SVG import (M1.3, M1.4), profile/pocket/drill in `job/1` (M1.5), drilling, ordering, profile with tabs, offset and zigzag pockets, ramp/helix entries and arc leads, unreachable-material warnings (M1.7–M1.12), tested against the definitions (offsets, coverage, no gouge); DXF/SVG parts in `part.import` and `job.run`, verified against the setup's `verify_part` (M1.6) or, without it, against a part derived from the drawing and the operations (M1.16); 10 generated 2D corpus parts (DXF in mm and inch, SVG; profile, pocket, drill, two tools) with goldens, floors and injected-fault tests, 15 in all (M1.14). `cargo xtask ci` passes locally | measured |
| Remaining to **v1.0** (M1–M5, 3-axis) | **~570 agent-hours** | estimated: the open M1 packages (M1.13, M1.15, M1.17: 32 h) plus the M2–M5 estimates; so far estimates run 5–8× high ([roadmap.md](docs/roadmap.md), D39) |
| Remaining to **4th axis** (M6–M7) | **~290 agent-hours** (±100 %) | estimated |
| Owner questions open | **0** | counted from the issue tracker |

Corpus coverage, gouge and rapid errors, and analytic checks become the headline numbers once
M0 lands; they are measured by the oracle, never estimated.

## Milestones

| Milestone | Scope | Estimate | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code parser, heightmap oracle, CLI, MCP | ≈ 78 h | — |
| M1 | 2.5D core: profile, pocket, zigzag, drilling, entries, ordering, DXF/SVG, LinuxCNC and Smoothieware posts | ≈ 166 h | — |
| M2 | Desktop UI v1 | ≈ 120 h | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | ≈ 166 h | — |
| M4 | Adaptive clearing (Stage A) and rest machining | ≈ 150 h | — |
| M5 | v1.0 release: all v1 controllers, machine library, engraving, installers | ≈ 102 h | — |
| M6 | Indexed 4th axis (3+1) | ≈ 130 h | — |
| M7 | Wrapped and simultaneous 4th axis | ≈ 160 h | — |

## Waiting on the owner

Agent time is not what limits progress; these items are (D39). In order:

1. The M1 oracle (M1.15: arcs and helices, `KeepOut`, achievable surface, G61) and the
   verification reference crate (M1.17, D36): written by you, or assigned to an oracle-only agent
   session (D33; not one that wrote M1 generators). Every other open M1 package waits on M1.15,
   so until it is assigned no agent can take M1 work.
2. The Smoothieware hardware check (I/J mode, preamble words, firmware build, arc-radius check;
   architecture §6), before its post (M1.13).
3. Push the research notes to `p3rd1x/pathcraft-research` (D34).
4. At the end of M1: cut at least 3 corpus 2.5D parts on the Smoothieware machine for alpha
   ([stages](docs/roadmap.md#stages)).
5. Open pull requests waiting for review or merge.
