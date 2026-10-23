# AGENTS.md — working on pathcraft

pathcraft is an MIT OR Apache-2.0, pure-Rust, multi-axis CAM program for CNC mills and routers. It
turns parts (STL, STEP, DXF/SVG) into **verified** G-code, and runs as a desktop app, a CLI and an
MCP server. v1.0 machines in 3 axes; the 4th axis follows in M6 and M7, and every format is
multi-axis from the start ([architecture §12](docs/architecture.md#12-multi-axis-design)).
Read this file fully before your first change. The architecture is in
[docs/architecture.md](docs/architecture.md).

> **Status: Phase 1, plan only.** There is no Cargo workspace yet. The crates, `cargo xtask`
> commands, `cargo deny` config, `ATTRIBUTION.md`, `CODEOWNERS` and `oracle/tolerances.json`
> named below are **planned**. Work package **M0.1** in [docs/roadmap.md](docs/roadmap.md)
> creates them. Until it lands, run only the checklist items whose tools exist, and say in your
> log entry which ones you skipped.

## Golden rules

1. **Never emit unsafe G-code.** This outranks feature work. Every program must pass the
   verifier (`oracle/`). Every preamble explicitly sets units, plane and absolute mode. There is no
   flag to skip verification, and none may be added.
2. **Never fail silently.** Unreachable regions become warnings with locations. Unsupported
   parameters, geometry, tool axes or dialect features return errors. Never skip, clamp or drop
   anything without a diagnostic.
3. **Never panic in non-test code.** `unwrap`, `expect`, `panic!`, `todo!` and `unimplemented!`
   are denied by clippy. Every crash fix ships with a regression test. No `unsafe` (every crate
   has `#![forbid(unsafe_code)]`).
4. **Tests are the gate.** Every change comes with tests. Golden G-code files live in
   `tests/golden`. Corpus results may only improve: raise floors, never lower them.
5. **Clean-room and license hygiene.**
   - Implement from papers, textbooks and public specs.
   - Never read the source code of copyleft CAM or firmware projects (e.g. FreeCAD CAM,
     OpenCAMLib, hronn, GRBL, LinuxCNC, PyCAM, CAMotics, Marlin). Reading controller
     *documentation* for dialect behaviour is fine.
   - pathcraft is dual-licensed **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`). Every
     crate declares `license = "MIT OR Apache-2.0"`. Contributions are accepted under the same
     terms.
   - Only add dependencies with permissive licenses (such as MIT, Apache-2.0, BSD, ISC, Zlib,
     BSL-1.0; no copyleft). Prefer dependencies that are themselves available under MIT. A
     dependency that is Apache-2.0 only binds everyone who receives pathcraft under MIT, too, so
     mark it as such in `ATTRIBUTION.md`. Verify licenses from the actual license files (not
     memory, not just the `license` field), and record each one in `ATTRIBUTION.md`.
     `cargo deny check licenses` must pass.
6. **Log your work.** After every task, add a new log entry file
   (`log/YYYY-MM-DD-<work-package-id>-<slug>.md`, see [log/devlog.md](log/devlog.md)) with what
   landed, measured numbers (corpus coverage, runtimes, test counts) and what is still open.
   Never edit another agent's entry. Keep the tree building at every step.
7. **Multi-axis-ready, 3-axis-implemented.** Do not bake 3 axes into types, formats or
   interfaces. Positions are `Pose`s (tip + tool-axis vector) in the workpiece frame; clearance
   is a surface, not a Z value; joint values come only from `pathcraft-kin`. Where v1 supports
   only the 3-axis case, match the full enum and return `unsupported_axis_mode` for the rest.
   Never silently treat a tool axis as +Z.

## Orientation

| You want to… | Look at |
|---|---|
| Understand the design | [docs/architecture.md](docs/architecture.md) |
| Know what to build next | [docs/roadmap.md](docs/roadmap.md), the claims in `log/claims/`, then the "Open" items of the newest entries in `log/` |
| Know what the owner decided | [docs/decisions.md](docs/decisions.md) |
| Find the algorithm and its sources | [plan/research.md](plan/research.md) |
| Add an operation | `crates/strategy/src/<op>/`, a new `OpKind` variant in `crates/job`, a corpus entry |
| Add a machine with rotary axes | a kinematic chain in `machines/*.json` (architecture §5); new joint kinds go in `crates/kin` |
| Add a controller | a `Dialect` value in `crates/post/src/dialects/`, golden tests, dialect notes in research.md |
| Add a command | `crates/engine/src/commands/<area>.rs`, register it, add `docs()` examples (they run as tests) |
| Check a G-code file | `pathcraft verify file.nc --part part.stl --job job.json` |
| Tolerances | `oracle/tolerances.json` — **owner only** |

## Workspace map

| Layer | Path | Crate | Notes |
|---|---|---|---|
| L0 | `crates/geom` | pathcraft-geom | vectors, curves, polygons, offsets, `geom::m` deterministic math |
| L0 | `crates/mesh` | pathcraft-mesh | triangle mesh, STL, BVH, slicing |
| L0 | `crates/tool` | pathcraft-tool | cutter and holder data, profile function |
| L0 | `crates/kin` | pathcraft-kin | kinematic chains, forward/inverse kinematics, rotary unwrapping |
| L1 | `crates/job` | pathcraft-job | serde job model, machine definitions |
| L1 | `crates/ir` | pathcraft-ir | machine-neutral toolpath IR |
| L1 | `crates/import` | pathcraft-import | DXF, SVG, STEP (bytes in) |
| L2 | `crates/strategy` | pathcraft-strategy | one module per operation |
| L3 | `crates/linking` | pathcraft-linking | leads, ramps, retracts, ordering |
| L4 | `crates/post` | pathcraft-post | dialect-driven post processors |
| L4 | `crates/gcode` | pathcraft-gcode | parser and interpreter (depends on geom **only**) |
| L4½ | `oracle/` | pathcraft-oracle | simulator and verifier — **owner approval required** |
| L5 | `crates/engine` | pathcraft-engine | command registry, session, pipeline |
| L6 | `crates/{cli,mcp,ui}` | pathcraft, pathcraft-mcp, pathcraft-ui | front ends; no CAM logic |
| — | `xtask/` | xtask | `layers`, `verify-corpus`, `golden`, `wasm-check`, `floors` |
| data | `machines/`, `corpus/`, `tests/golden/` | | |

A crate may depend only on lower layers. The oracle may depend only on geom, mesh, tool, kin and
gcode. `cargo xtask layers` enforces both. L0–L5 and the oracle must build for
`wasm32-unknown-unknown`: no `std::fs`, no threads, and no C build dependencies.

## Picking work

1. Take the earliest unfinished milestone in `docs/roadmap.md`. Within it, take a work package
   (ID `Mn.k`) that has no file in `log/claims/`. Claim it first: commit
   `log/claims/<ID>.md` (agent name, date, branch) on its own and push or merge it before you
   start. Two agents claiming the same ID then collide on that one file, which is the point. Delete
   your claim file in the commit that finishes the package.
2. Check the package's milestone in the "Blocks" column of [docs/decisions.md](docs/decisions.md).
   If a decision that blocks it is still OPEN, do not start. Pick unblocked work or ask the owner.
3. Prefer work that moves a corpus metric or unblocks another item.
4. If the work needs an owner decision that is not in `docs/decisions.md`, stop and ask. Do not
   guess.
5. If you find a bug in the oracle, or think a tolerance is wrong, **do not edit `oracle/`**.
   Write it up as `log/oracle-issues/YYYY-MM-DD-<slug>.md` with a reproducer.

### Task IDs

Every commit subject starts with its work package ID: `M0.4: facing strategy`. Branch names and
log entry file names carry the same ID. Work that belongs to no package (typo fixes, doc
cleanups) uses `chore:`.

## Parallel agents

- Each agent works in its **own git worktree** on its own branch, never in a checkout another
  agent is using: `git worktree add ../pathcraft-<ID> -b <ID>-<slug>`. Each worktree then has
  its own `target/` dir. Remove the worktree when your branch has merged.
- One strategy per agent, in its own module (`crates/strategy/src/<op>/`). Shared changes to
  `geom`, `job` or `ir` go in a separate, small PR first, and are announced in that PR's log
  entry under a **Shared change** heading.
- The oracle is never written by an agent that is also writing strategies, linking or posts in
  the same milestone. Oracle work packages land before the generator packages they judge, and
  are reviewed by the owner.
- Never edit `oracle/`, `oracle/tolerances.json`, or corpus floors downward without owner approval.
  Raising a floor is allowed and encouraged.
- Do not regenerate goldens you did not intend to change. If `xtask golden` shows unrelated
  diffs, stop and investigate.
- Rebase before you finish. Do not force-push shared branches.

## Before you finish (checklist)

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask layers`
- [ ] `cargo xtask wasm-check`
- [ ] `cargo xtask golden` (no unintended diffs; intended diffs reviewed and blessed)
- [ ] `cargo xtask verify-corpus` (no errors, no floor regressions; raise floors you improved)
- [ ] `cargo deny check` (licenses and advisories). New dependencies are recorded in `ATTRIBUTION.md`
      with the license file you read.
- [ ] New behaviour has tests. A crash fix has a regression test.
- [ ] No new 3-axis assumption in a type, format or interface (golden rule 7).
- [ ] No new `HashMap` iteration, `f64::sin`-style calls or wall-clock time in output paths (§10 of
      the architecture).
- [ ] A new log entry in `log/` (what landed, numbers, what's open), and your claim file in
      `log/claims/` deleted.
- [ ] Commit subjects start with the work package ID.
