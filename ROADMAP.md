# PathCraft roadmap

**Stage: plan (Phase 1)** · next: pre-alpha, at the end of M0 (the walking skeleton with the oracle), M0.1–M0.5, M0.8 and M0.12 done

> **Last reviewed:** 2026-10-23 · **Last updated:** 2026-10-23 · **Change:** minor (M0.5 GRBL post landed; D25, D26 answered)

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
| Code | workspace skeleton, xtask gates, CI (M0.1); Vec3/Pose, STL import, flat cutter (M0.2); job, machine and IR formats with schemas (M0.3); facing strategy and linking (M0.4); kinematics `fk`, `ik`, `unwrap` (M0.12); engine registry with 5 commands (M0.8); CLI without run/verify/render yet (M0.9, part); GRBL post (M0.5) | measured |
| Remaining to **v1.0** (M0–M5, 3-axis) | **~762 agent-hours** (±50 %) | estimated; sum of the milestone estimates in [roadmap.md](docs/roadmap.md) |
| Remaining to **4th axis** (M6–M7) | **~290 agent-hours** (±100 %) | estimated |
| Owner questions blocking **M0** | **0** | counted from the M0 "Blocked by" line |

Corpus coverage, gouge and rapid errors, and analytic checks become the headline numbers once
M0 lands; they are measured by the oracle, never estimated.

## Milestones

| Milestone | Scope | Estimate | Blocked by |
|---|---|---|---|
| M0 | Walking skeleton: facing, GRBL post, G-code parser, heightmap oracle, CLI, MCP | ≈ 78 h | — |
| M1 | 2.5D core: profile, pocket, zigzag, drilling, entries, ordering, DXF/SVG, LinuxCNC and Smoothieware posts | ≈ 146 h | — |
| M2 | Desktop UI v1 | ≈ 120 h | — |
| M3 | 3D finishing and roughing, STEP and 3MF import | ≈ 166 h | — |
| M4 | Adaptive clearing (Stage A) and rest machining | ≈ 150 h | — |
| M5 | v1.0 release: all v1 controllers, machine library, engraving, installers | ≈ 102 h | — |
| M6 | Indexed 4th axis (3+1) | ≈ 130 h | — |
| M7 | Wrapped and simultaneous 4th axis | ≈ 160 h | — |

## What's next

1. Answer the owner questions that block M0.
2. M0.1: repository skeleton (Cargo workspace, lints, `deny.toml`, xtask, CI, `ATTRIBUTION.md`).
3. The oracle work package (M0.7) lands before the generators it judges.
