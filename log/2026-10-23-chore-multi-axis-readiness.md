# 2026-10-23 — chore: multi-axis-ready architecture

Agent: Claude Code (Opus 5.5). Branch: main (uncommitted, for owner review).

**Landed**
- Positioning: pathcraft is a multi-axis CAM program; v1.0 machines in 3 axes (README,
  AGENTS.md, architecture §1).
- Architecture: new L0 crate `pathcraft-kin` (kinematic chains, `fk`/`ik`/`unwrap`, §5.1);
  IR in the workpiece frame with `Pose` hints, `Block.axis_mode`, `Reorient`, tool-tip feed and
  interpolation semantics (§4); job `tool_axis`, `workholding`, `clearance: Plane | Cylinder`,
  fixture `frame`, tool `gauge_length` (§3); machine axes with `dir`/`pivot`/`range` and a serial
  chain (§5); dialect `rotary` table (§6); joint-space parser events and `G93` (§7); oracle FK step,
  pose-based `StockModel::sweep`, `HeightField` split (§8); §12 rewritten as the multi-axis
  design; shared error code `unsupported_axis_mode` (§13).
- Roadmap: M0 grows to ≈ 76 h (M0.3 +2 h, new M0.12 `kin` 4 h) with readiness exit criteria;
  new M6 (indexed 4th axis, ≈ 130 h) and M7 (wrapped/simultaneous 4th axis, ≈ 160 h).
- Decisions: D22 (multi-axis scope and order), blocks M6.
- AGENTS.md golden rule 7 (multi-axis-ready, 3-axis-implemented), `crates/kin` in the map,
  checklist item.
- research.md: tri-dexel placed in M6; multi-axis open-items entry.

**Numbers**
- Roadmap: v1.0 ≈ 746 agent-hours (M0 76); M6 + M7 ≈ 290 h (±100 %).

**Skipped checks**
- All `cargo` checks: no workspace exists yet.

**Open**
- Owner: D22, and whether a 4th-axis machine or simulator is available for M6 sign-off.
- Multi-axis research (controller rotary support, IK singularities, wrapped strategies) before M6.
- The oracle sections (§8) changed as a proposal; they need owner review like the rest of §8.
