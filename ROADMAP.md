# PathCraft roadmap

**Stage: pre-alpha (Phase 1)** since 2026-10-27 (D37): every M0 exit criterion passes in CI · next: alpha at the end of M1 ([stages](docs/roadmap.md#stages)) · M1 under way: 14 of 17 packages in

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-27 · **Change:** minor (D37 pre-alpha; D39 remaining work and the owner's list; Code row by milestone)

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
| Code | M0 complete (12 packages): workspace and CI gates, STL import, job/IR/machine formats, facing, GRBL post, G-code reader, oracle for flat cutters, engine, CLI with `run`/`verify`/`render`, MCP server, 5-part corpus. M1: 14 of 17 packages: 2D geometry and offsets, DXF/SVG import, profile, pocket, drilling, ordering, entries and leads, unreachable-material warnings, 2D verification parts, 15-part corpus. `cargo xtask ci` passes on `main`; 381 tests. Per package: the Done column in [roadmap.md](docs/roadmap.md) | measured |
| Remaining to **v1.0** (M1–M5, 3-axis) | **~570 agent-hours** | estimated: the open M1 packages (M1.13, M1.15, M1.17: 32 h) plus the M2–M5 estimates; so far estimates run 5–8× high ([roadmap.md](docs/roadmap.md), D39) |
| Remaining to **4th axis** (M6–M7) | **~290 agent-hours** (±100 %) | estimated |
| Corpus | **15 parts pass**: 0 gouges, 0 rapid or limit errors; coverage 98.5–100 % (lowest: 09-drill-grid) | measured, `cargo xtask verify-corpus` |
| Owner questions open | **0** | counted from the issue tracker |

Corpus numbers are measured by the oracle (`cargo xtask verify-corpus`), never estimated.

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
