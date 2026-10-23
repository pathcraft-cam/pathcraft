# 2026-10-23 — chore: dual license MIT OR Apache-2.0

Agent: Claude Code (Opus 5.5). Branch: main (uncommitted, for owner review).

**Landed**
- `LICENSE` renamed to `LICENSE-APACHE` (git mv); new `LICENSE-MIT`.
- `NOTICE`, `README.md` (license section with the usual contribution clause), `AGENTS.md`
  (rule 5: dual license, crate `license` field, dependency policy), `docs/decisions.md`
  (D10 inbound = outbound under MIT OR Apache-2.0; D21 patent-grant note).
- Supersedes the "Apache-2.0 only" wording in `log/2026-10-23-chore-workflow-docs.md`.

**Numbers**
- Candidate dependencies in `plan/research.md` that are Apache-2.0 only (no MIT option): truck-*,
  ruststep, nalgebra, approx, parry3d, rmcp (in transition from MIT).

**Skipped checks**
- All `cargo` checks: no workspace exists yet.

**Open**
- Owner: copyright holder in `LICENSE-MIT` and `NOTICE` ("The pathcraft contributors") is a
  placeholder.
