# pathcraft roadmap

**Stage: plan (Phase 1)** · next: pre-alpha, at the end of M0 (the walking skeleton with the oracle), once its owner questions are answered

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-23 · **Change:** minor (stage gates; links to gcode.md and oracle.md)

pathcraft turns parts (STL, STEP, DXF/SVG) into G-code that an independent simulator has verified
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
| Code | none yet | measured |
| Remaining to **v1.0** (M0–M5, 3-axis) | **~746 agent-hours** (±50 %) | estimated; sum of the milestone estimates in [roadmap.md](docs/roadmap.md) |
| Remaining to **4th axis** (M6–M7) | **~290 agent-hours** (±100 %) | estimated |
| Owner questions blocking **M0** | **12** (D2, D6, D9, D10, D11, D13–D19) | counted from the M0 "Blocked by" line |

Corpus coverage, gouge and rapid errors, and analytic checks become the headline numbers once
M0 lands; they are measured by the oracle, never estimated.

## Milestones

| Milestone | Scope | Estimate | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code parser, heightmap oracle, CLI, MCP | ≈ 76 h | D2, D6, D9, D10, D11, D13–D19 |
| M1 | 2.5D core: profile, pocket, zigzag, drilling, entries, ordering, DXF/SVG, LinuxCNC and grblHAL posts | ≈ 140 h | D3, D4, D12 |
| M2 | Desktop UI v1 | ≈ 120 h | D5, D7 |
| M3 | 3D finishing and roughing, STEP import | ≈ 160 h | D20 |
| M4 | Adaptive clearing and rest machining | ≈ 150 h | D21 |
| M5 | v1.0 release: all v1 controllers, machine library, engraving, installers | ≈ 100 h | D1, D8, D23 |
| M6 | Indexed 4th axis (3+1) | ≈ 130 h | D22 |
| M7 | Wrapped and simultaneous 4th axis | ≈ 160 h | — |

## What's next

1. Answer the owner questions that block M0.
2. M0.1: repository skeleton (Cargo workspace, lints, `deny.toml`, xtask, CI, `ATTRIBUTION.md`).
3. The oracle work package (M0.7) lands before the generators it judges.
