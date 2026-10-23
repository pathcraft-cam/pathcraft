# pathcraft devlog

Append-only. Newest entry at the bottom. Each entry: what landed, measured numbers, what is open.

## In progress (claims)

_none_

## Oracle issues for the owner

_none_

---

## 2026-10-22 — Phase 1: research and plan

**Landed**
- `plan/research.md`: algorithm survey (2.5D, 3D, simulation), controller dialects, crate
  license verification (from license files fetched from the repositories).
- `docs/architecture.md`: crate map and layers, job model, IR, machine format, posts, parser,
  oracle with proposed tolerances, command registry, determinism, wasm boundary, multi-axis seams.
- `docs/roadmap.md`: M0–M5 with measurable exit criteria; ≈ 740 agent-hours to v1.0.
- `docs/decisions.md`: 21 owner decisions (D1–D21), all OPEN.
- `AGENTS.md`, `CLAUDE.md`.

**Numbers**
- No product code yet (by design). The tree has no Cargo workspace yet.
- 38 core-candidate crates compiled together for wasm32-unknown-unknown in a scratch check; transitive graph of 281 crates, all permissive.
- Roadmap total ≈ 740 agent-hours (M0 70, M1 140, M2 120, M3 160, M4 150, M5 100).

**Open**
- Owner answers to D1–D21.
- Unverified citations listed in research.md (Parts A–C "not verified" notes) need checking before use.
- FluidNC dialect facts are unverified (wiki unreachable during research).
- Patent freedom-to-operate review for adaptive Stage B (D21).
- Phase 2 (M0) starts only after approval.
