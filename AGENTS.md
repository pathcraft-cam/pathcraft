# AGENTS.md — working on pathcraft

pathcraft is an Apache-2.0, pure-Rust CAM program for desktop 3-axis CNC mills. It turns parts
(STL, STEP, DXF/SVG) into **verified** G-code, and runs as a desktop app, a CLI and an MCP server.
Read this file fully before your first change. The architecture is in
[docs/architecture.md](docs/architecture.md).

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
   - Only add dependencies whose licenses are compatible with MIT OR Apache-2.0. Verify this
     from the actual license files (not memory, not just the `license` field), and record each
     one in `ATTRIBUTION.md`. `cargo deny check licenses` must pass.
6. **Log your work.** After every task, append to `log/devlog.md` what landed, measured numbers
   (corpus coverage, runtimes, test counts) and what is still open. Keep the tree building at every
   step.

## Orientation

| You want to… | Look at |
|---|---|
| Understand the design | [docs/architecture.md](docs/architecture.md) |
| Know what to build next | [docs/roadmap.md](docs/roadmap.md), then the open items at the end of [log/devlog.md](log/devlog.md) |
| Know what the owner decided | [docs/decisions.md](docs/decisions.md) |
| Find the algorithm and its sources | [plan/research.md](plan/research.md) |
| Add an operation | `crates/strategy/src/<op>/`, a new `OpKind` variant in `crates/job`, a corpus entry |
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

A crate may depend only on lower layers. The oracle may depend only on geom, mesh, tool and
gcode. `cargo xtask layers` enforces both. L0–L5 and the oracle must build for
`wasm32-unknown-unknown`: no `std::fs`, no threads, and no C build dependencies.

## Picking work

1. Take the earliest unfinished milestone in `docs/roadmap.md`. Within it, take an item that is
   not claimed in the devlog's "in progress" list. Add your claim (agent name, item, date) there
   first.
2. Prefer work that moves a corpus metric or unblocks another item.
3. If the work needs an owner decision that is not in `docs/decisions.md`, stop and ask. Do not
   guess.
4. If you find a bug in the oracle, or think a tolerance is wrong, **do not edit `oracle/`**.
   Write it up in the devlog under "Oracle issues for the owner" with a reproducer.

## Parallel agents

- Each agent uses its own target dir: `export CARGO_TARGET_DIR=target/agent-<name>`.
  Never share one with another running agent.
- One strategy per agent, in its own module (`crates/strategy/src/<op>/`). Shared changes to
  `geom`, `job` or `ir` go in a separate, small PR first, and must be announced in the devlog.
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
- [ ] No new `HashMap` iteration, `f64::sin`-style calls or wall-clock time in output paths (§10 of
      the architecture).
- [ ] `log/devlog.md` updated: what landed, numbers, what's open.
