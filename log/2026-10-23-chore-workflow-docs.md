# 2026-10-23 — chore: project workflow docs

Agent: Claude Code (Opus 5.5). Branch: main (uncommitted, for owner review).

**Landed**
- Compared the setup with the ArtCraft projects (storytold/gridcraft `AGENTS.md`, repo layout).
- `AGENTS.md`: Phase 1 status note (tooling is planned, created by M0.1); Apache-2.0-only
  dependency wording; claims as `log/claims/<ID>.md`; one git worktree per agent instead of a
  shared checkout with per-agent target dirs; work package IDs in commits, branches and log
  entries; check the "Blocks" column before starting; oracle written separately from generators.
- `CLAUDE.md` imports `@AGENTS.md`.
- `log/`: one file per entry instead of one append-only file; `devlog.md` now holds the
  conventions. The 2026-10-22 entry moved to `log/2026-10-22-phase1-research-and-plan.md`.
- `docs/roadmap.md`: M0 work packages numbered M0.1–M0.11; M0.1 is the repo skeleton.
- `docs/decisions.md`: summary table and a "Blocks" line per decision.
- `README.md`, `NOTICE`.

**Numbers**
- 12 of 21 decisions block M0: D2, D6, D9, D10, D11, D13, D14, D15, D16, D17, D18, D19.

**Skipped checks**
- All `cargo` checks: no workspace exists yet.

**Open**
- Owner: confirm the "Blocks" assignments in `docs/decisions.md`, then answer the M0 blockers.
- Owner: the copyright line in `NOTICE` ("The pathcraft contributors") is a placeholder.
- Not done (needs code, part of M0.1 or later): `cargo xtask ci`, CI workflow, toolchain pin,
  devcontainer additions, exit criteria as tests, early fuzzing, corpus generated in code,
  per-module source citations, splitting `plan/research.md`.
