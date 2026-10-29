# AGENTS.md — working on PathCraft

PathCraft is an MIT OR Apache-2.0, pure-Rust, multi-axis CAM program for CNC mills and routers. It
turns parts (STL, STEP, DXF/SVG) into **verified** G-code, and runs as a desktop app, a CLI and an
MCP server. v1.0 machines in 3 axes; the 4th axis follows in M6 and M7, and every format is
multi-axis from the start ([architecture §12](docs/architecture.md#12-multi-axis-design)).
Read this file fully before your first change. The architecture is in
[docs/architecture.md](docs/architecture.md); the one-page status is [ROADMAP.md](ROADMAP.md).

PathCraft is an independent project. Its layout and workflow (apps/ and crates/, the never-crash
and asset rules, status lines on progress docs, maintainer-local notes) are inspired by the ArtCraft
apps such as `storytold/gridcraft` and `storytold/photocraft`, but PathCraft is not part of
ArtCraft: it shares no code, standards or dependencies with them, and this file is the only rule
set that applies here.

The name is written **PathCraft** in user-facing text (UI, window titles, installers, docs prose)
and **pathcraft** for machine names (crates, binaries, file names, schema ids, paths).

> **Status:** the current stage and milestone are stated once, in [ROADMAP.md](ROADMAP.md); this
> file does not repeat them. `cargo xtask` has `ci`, `layers`, `wasm-check`, `assets`, `golden`,
> `verify-corpus` and `floors`. `cargo xtask ci` names any gate it did not run (`--no-deny`); say
> in your commit message which ones you skipped.

## Golden rules

1. **Never emit unsafe G-code.** This outranks feature work. Every program must pass the
   verifier (`oracle/`). Every preamble explicitly sets units, plane and absolute mode. There is no
   flag to skip verification, and none may be added.
2. **Never fail silently.** Unreachable regions become warnings with locations. Unsupported
   parameters, geometry, tool axes or dialect features return errors. Never skip, clamp or drop
   anything without a diagnostic.
3. **Never crash.** A malformed STL, DXF, SVG, STEP or G-code file, a bad job, machine or tool
   file, or a bad CLI or MCP parameter must produce an error the user or agent can act on, never a
   panic.
   - **No panics in non-test code:** `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!` and
     `unimplemented!` are denied by clippy (every crate carries `#![deny(clippy::unwrap_used,
     clippy::expect_used, clippy::panic, clippy::unreachable, clippy::todo,
     clippy::unimplemented)]`; `clippy.toml` allows them in tests only). Unfinished features
     return an "unsupported" error. No `unsafe` (every crate has `#![forbid(unsafe_code)]`).
   - **Input-derived numbers are hostile.** Use `get()` instead of `[i]`/`[a..b]` when the
     position comes from a file, a parameter or arithmetic on them; use checked or saturating
     arithmetic for counts, lengths and offsets; reject NaN and infinite coordinates at the
     boundary; cap allocations sized by input (triangle counts, grid cells, line lengths).
   - **Bound recursion and iteration:** offset trees, B-rep topology and canned-cycle expansion
     get depth or step limits, and cyclic input returns an error.
   - **Don't cascade:** handle lock poisoning, and treat thread joins as `Result`s.
   - **Last-resort guard:** native front ends catch an escaped panic around command dispatch and
     turn it into an `internal_panic` error. A caught panic never writes G-code: the command
     fails and leaves its output unwritten (rule 1). The guard is a safety net, not a licence;
     it does not exist on wasm, where panics abort.
   - **Prove it:** every crash fix ships with a small synthetic regression test that panicked
     before the fix.
4. **Tests are the gate.** Every change comes with tests. Golden G-code files live in
   `tests/golden`. Corpus results may only improve: raise floors, never lower them.
5. **Clean-room and license hygiene.**
   - Implement from papers, textbooks and public specs. Each algorithm module starts with a
     `//! Source:` note naming what it implements (paper, book chapter, spec section). That note
     is the public provenance; the research notes behind it are local (see "Local research notes").
   - Never read the source code of copyleft CAM or firmware projects (e.g. FreeCAD CAM,
     OpenCAMLib, hronn, GRBL, grblHAL, FluidNC, LinuxCNC, Marlin, PyCAM, CAMotics, Kiri:Moto,
     libactp). Reading controller
     *documentation* for dialect behaviour is fine.
   - PathCraft is dual-licensed **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`). Every
     crate declares `license = "MIT OR Apache-2.0"`. Contributions are accepted under the same
     terms, with the clean-room statement ([CONTRIBUTING.md](CONTRIBUTING.md)); no CLA and no
     DCO sign-off (D31).
   - Only add dependencies with permissive licenses (such as MIT, Apache-2.0, BSD, ISC, Zlib,
     BSL-1.0, Unicode-3.0; no copyleft). Prefer dependencies that are themselves available under
     MIT. A dependency that is Apache-2.0 only binds everyone who receives PathCraft under MIT,
     too, so mark it as such in `ATTRIBUTION.md`. Verify licenses from the actual license files
     (not memory, not just the `license` field), and record each one in `ATTRIBUTION.md`.
     `cargo deny check licenses` must pass.
6. **Docs describe the present; git keeps the history.** Edit docs in place so they always
   state the current design. There is no devlog. The record of a change is its commit message:
   what landed and why, measured numbers (corpus coverage, runtimes, test counts), skipped
   checks, and what is still open. Open items that outlive your branch go into the "Open"
   list in [docs/roadmap.md](docs/roadmap.md), or into an `owner-question` issue if they need the owner
   (see "Owner questions"). Keep the tree building at every step. [ROADMAP.md](ROADMAP.md)
   and every file in `docs/` start with a status line:
   `> **Last reviewed:** … · **Last updated:** … · **Change:** minor|major (what)`.
   Update "Last updated" and "Change" when you edit the doc, and "Last reviewed" when you check
   the whole doc against the code. Every doc is checked when a milestone closes: the pull
   request that finishes its last package reviews `ROADMAP.md` and each file in `docs/` against
   the code, fixes what is stale and updates "Last reviewed" (D40). The docs carry no revision
   history; that stays in git.
7. **Multi-axis-ready, 3-axis-implemented.** Do not bake 3 axes into types, formats or
   interfaces. Positions are `Pose`s (tip + tool-axis vector) in the workpiece frame; clearance
   is a surface, not a Z value; joint values come only from `pathcraft-kin`. Where v1 supports
   only the 3-axis case, match the full enum and return `unsupported_axis_mode` for the rest.
   Never silently treat a tool axis as +Z.
8. **No vendor assets; every asset licensed and attributed.** This rule is absolute.
   - Never use iconography, images, artwork, fonts, templates, post-processor files, tool or
     material libraries, machine definitions or sample files from Autodesk (Fusion, HSM),
     Vectric (VCarve, Aspire), Carbide 3D (Carbide Create), Mastercam, Estlcam or any other
     vendor, not even redrawn or "inspired-by" copies. Feature names and G-code words are fine.
   - Every asset (icon, image, font data, machine or tool data, corpus part) is original work by a
     contributor, public domain / CC0, or under a licence that allows redistribution (no NC/ND).
     It gets a row in `ATTRIBUTION.md` (path, author, source, licence) in the same change;
     `cargo xtask assets` enforces it. Prefer art and sample parts generated in code.
   - **Fonts are never committed.** They are an optional build input outside the repository
     (`PATHCRAFT_FONTS_DIR`, a directory of font files, each with its licence). The UI puts them
     before egui's bundled fonts (OFL-1.1 and Ubuntu Font Licence, allowed for egui's font crate
     only, D45), and an engraving operation that needs a missing font returns an error (rule 2). Single-line engraving fonts (Hershey data) are supplied the same
     way.
   - Never commit screenshots of other CAM programs.

## Orientation

| You want to… | Look at |
|---|---|
| Understand the design | [docs/architecture.md](docs/architecture.md); the verifier in [docs/oracle.md](docs/oracle.md); G-code output and parser rules in [docs/gcode.md](docs/gcode.md) |
| Know what to build next | [ROADMAP.md](ROADMAP.md) for the stage; [docs/roadmap.md](docs/roadmap.md): work packages, "Blocked by" lines, "Open" list; open pull requests (and `git branch -a`) for claimed packages |
| Know what the owner decided | The docs. Text marked **(proposed, open: Dn)** is not decided yet (see "Owner questions") |
| Know why something is the way it is | `git log -S '<text>'` or `git blame` on the doc line; the commit message says why |
| Find the algorithm and its sources | `local/research/` (the `pathcraft-research` repository, see "Local research notes"); the `//! Source:` note of the module |
| Add an operation | `crates/strategy/src/<op>/`, a new `OpKind` variant in `crates/job`, a corpus entry |
| Add a machine with rotary axes | a kinematic chain in `machines/*.json` (architecture §5); new joint kinds go in `crates/kin` |
| Add a controller | a `Dialect` value in `crates/post/src/dialects/`, golden tests, controller facts in `local/research/controller-dialects.md` |
| Add a command | `crates/engine/src/commands/<area>.rs`, register it, add `docs()` examples (they run as tests) |
| Check a G-code file | `pathcraft-cli verify file.nc --job job.json` (the part and stock come from the job) |
| Tolerances | `oracle/tolerances.json` and [docs/oracle.md](docs/oracle.md) §3 — **owner only** |

## Workspace map

| Layer | Path | Crate | Notes |
|---|---|---|---|
| L0 | `crates/geom` | pathcraft-geom | vectors, curves, polygons, offsets, `geom::m` deterministic math |
| L0 | `crates/mesh` | pathcraft-mesh | triangle mesh, STL read and write |
| L0 | `crates/tool` | pathcraft-tool | cutter and holder data, profile function |
| L0 | `crates/kin` | pathcraft-kin | kinematic chains, forward/inverse kinematics, rotary unwrapping |
| L1 | `crates/job` | pathcraft-job | serde job model, machine definitions |
| L1 | `crates/ir` | pathcraft-ir | machine-neutral toolpath IR |
| L1 | `crates/import` | pathcraft-import | DXF, SVG, 3MF, STEP (bytes in) |
| L2 | `crates/strategy` | pathcraft-strategy | one module per operation |
| L3 | `crates/linking` | pathcraft-linking | leads, ramps, retracts, ordering |
| L4 | `crates/post` | pathcraft-post | dialect-driven post processors |
| L4 | `crates/gcode` | pathcraft-gcode | parser and interpreter (depends on geom **only**) |
| L4½ | `oracle/` | pathcraft-oracle | simulator and verifier — **owner approval required** |
| L4½ | `crates/reference` | pathcraft-reference | verification reference: the part a 2D job is verified against (D36) — **owner approval required** |
| L5 | `crates/engine` | pathcraft-engine | command registry, session, pipeline |
| L6 | `crates/mcp`, `crates/ui-egui` | pathcraft-mcp, pathcraft-ui-egui | front-end libraries; no CAM logic; the UI crate is swappable |
| L7 | `apps/pathcraft`, `apps/pathcraft-cli` | pathcraft, pathcraft-cli | binaries: desktop app; CLI (including `pathcraft-cli mcp`) |
| — | `xtask/` | xtask | `ci` (runs every gate below), `layers`, `wasm-check`, `golden`, `verify-corpus`, `floors`, `assets` |
| data | `machines/`, `corpus/`, `tests/golden/` | | |

A crate may depend only on lower layers. The oracle may depend only on geom, mesh, tool, kin and
gcode, the reference only on geom, mesh, job and tool, and neither on a generator crate
(strategy, linking, post). `cargo xtask layers` enforces all of it. L0–L5 and the L4½ crates must build for
`wasm32-unknown-unknown`: no `std::fs`, no threads, and no C build dependencies. Nothing below L6
depends on egui, eframe, winit or rfd.

## Picking work

1. Take the earliest unfinished milestone in `docs/roadmap.md` whose "Blocked by" line is
   empty. Within it, take a work package (ID `Mn.k`) nobody has claimed: no open pull request
   has the ID in its title, and no branch carries it (`git branch -a --list '*<ID>*'`). The
   claim is a **draft pull request** titled `<ID>: <summary>`, opened with your first commit.
   Without GitHub access (a local agent), the claim is your branch `<ID>-<slug>`; local
   worktrees share branches, so a second agent sees it at once.
   When every open package of that milestone waits on the owner (an oracle package, a hardware
   check, an owner question or a review), the next milestone may start too (D41): take a
   package there that does not depend on the waiting ones. Free packages of the earlier
   milestone still come first, and it still closes first.
2. **One pull request per work package** (D32). Combine packages only when they cannot be
   reviewed apart, and say why in the description. Shared changes (`geom`, `job`, `ir`, the
   strategy output) go in their own small pull request first ("Parallel agents"); changes to `oracle/`,
   `crates/gcode/`, `crates/reference/` or `docs/oracle.md` always go in their own pull request. Name your branch
   `<ID>-<slug>` where you choose it; a branch name assigned by the session (cloud agents) is
   fine, because the pull request title carries the ID. After the pull request merges, the
   next package starts from the latest `main`, never on top of the merged branch.
3. Do not build on text marked **(proposed, open: Dn)**. Work that depends on it is blocked.
4. Prefer work that moves a corpus metric or unblocks another item.
5. If the work needs an owner decision that the docs do not settle, add a question (see
   "Owner questions") and stop that work. Do not guess.
6. If you find a bug in the oracle, or think a tolerance is wrong, **do not edit `oracle/`**.
   Open an issue labelled `oracle` with a reproducer (G-code, part, job, command).

## Owner questions

Open questions for the owner are **issues in the repository's GitHub tracker**, labelled
`owner-question` and titled `Dn: <question>`. Decided rules live only in the tracked docs and
config: questions outside the repo, decisions in the docs.

- **Ask the owner** (never decide yourself): anything in `oracle/`, `docs/oracle.md` or the
  tolerances; moving the project to the next stage (docs/roadmap.md, "Stages"); licenses
  outside the allowlist; patents; changes to a file format or schema version (additive changes before v1.0 excepted, D27); the golden rules
  and other safety rules; spending money; pushing to `main`; destructive git operations
  (force-push, history rewrites, deleting branches you did not create); anything these rules do
  not cover.
- **Adding a question:** take the next free ID `Dn`. IDs are never reused; the used ones are in
  `gh issue list --label owner-question --state all` and in the `Dn:` commits. Open the issue
  (`gh issue create --label owner-question`) with recommendation, alternatives and consequences
  in the body. Mark the affected doc text **(proposed, open: Dn)**, and add `Dn` to the "Blocked
  by" line of the earliest milestone it blocks in `docs/roadmap.md`. Without `gh` access, put the
  drafted issue in your final message and stop; the owner files it.
- **Applying an answer** (one commit, subject `Dn: <summary>`): write the answer into the docs or
  config it governs, remove the markers and the "Blocked by" entry, close the
  issue with `Closes #<n>` in the commit message, and put the answer, the rejected alternatives and the reason in the commit
  message body. For decisions with safety or legal weight (sender, cutter compensation, rapid
  policy, tolerances, licenses, patents), also keep one or two lines of reasoning next to the
  rule in the doc, so nobody undoes it without seeing why.
- **Oracle issues** (suspected oracle bugs, tolerances that look wrong) are issues labelled
  `oracle`, each with a reproducer. Only the owner acts on them (rule 1).
- The repository is private for now, so its issues are too. Before it goes public, the owner
  reviews the open `owner-question` and `oracle` issues, because they become public with it.

## Local research notes

The research behind the design (algorithms and their sources, controller dialect facts,
dependency licenses) lives in the private companion repository **`p3rd1x/pathcraft-research`**
(D34), which keeps its history and backup. It is checked out as `local/research/` in the main
checkout (gitignored; from any worktree:
`"$(git rev-parse --path-format=absolute --git-common-dir)/../local/research/"`):

```sh
git clone git@github.com:p3rd1x/pathcraft-research.git local/research
```

- **Cloud agents** attach the repository to their session and clone it to `local/research/`
  in their checkout before work that needs it. New facts are committed and pushed there, in a
  commit whose subject carries the same task ID as the PathCraft change that uses them.
- **Without access** to it, an agent does not skip the step silently: it writes the facts and
  their sources into the commit message of the PathCraft change, and says in the pull request
  that they still have to be copied into the research repository.

- Nothing tracked links into `local/`. A fact that the design relies on is written into the
  tracked docs (with its reasoning, for safety rules), and an algorithm's sources go into its
  `//! Source:` note (rule 5).
- Outside contributors without the notes ask a maintainer.

## Corpus repository

Real CAD files that cannot be generated in code (the STEP files of M3) live in the private
companion repository **`p3rd1x/pathcraft-corpus`** (D50), never in this one. It is checked out
as `local/corpus/` (gitignored), the same way as the research notes:

```sh
git clone git@github.com:p3rd1x/pathcraft-corpus.git local/corpus
```

- It holds the STEP files of NIST's MBE PMI test cases CTC, FTC and STC (33 files, AP203 and
  AP242, exported by several CAD programs; NIST: "can be used without any restrictions", with
  an acknowledgement in its README). HTC and MTC are not included: NIST publishes no STEP
  files for them.
- PathCraft pins a commit of it and checks every file against its `SHA256SUMS` before use.
  Files are only added, never changed or removed, so old pins keep working.
- Its `ATTRIBUTION.md` has a row per source, under the same rule as golden rule 8: no vendor
  sample files.
- Cloud agents attach and clone it like the research repository.
- The simple corpus parts are generated in code (`crates/engine/src/corpus_tests.rs`,
  rewritten by `cargo xtask golden --bless`) and live in `corpus/`.

## Task IDs

Every commit subject starts with its work package ID: `M0.4: facing strategy`. Pull request
titles carry the same ID (`M0.4: facing strategy`), and so do branch names you choose
(`M0.4-facing`). Commits that apply an owner answer use the question ID
(`D6: ...`). Work that belongs to no package (typo fixes, doc cleanups) uses `chore:`. The rule
applies to every commit, the owner's included.

Commits need no `Signed-off-by:` line (D31, [CONTRIBUTING.md](CONTRIBUTING.md)). An agent adds
its `Co-Authored-By:` trailer and never adds a sign-off on a human's behalf.

## Parallel agents

- Each agent works in its **own git worktree** on its own branch, never in a checkout another
  agent is using: `git worktree add ../pathcraft-<ID> -b <ID>-<slug>`. Each worktree then has
  its own `target/` dir. Remove the worktree when your branch has merged. A cloud agent has its
  own container and checkout, so it needs no worktree.
- One strategy per agent, in its own module (`crates/strategy/src/<op>/`). Shared changes to
  `geom`, `job`, `ir` or the strategy output (`crates/strategy/src/lib.rs`: `Toolpath`, `Chain`,
  `Context`; architecture §3, "Strategy output") go in a separate, small PR first. Its commit message body starts with
  `Shared change:` and names what other agents must rebase onto.
- **Oracle work by agents** (D33). The oracle's paths are `oracle/`, `oracle/tolerances.json`,
  `docs/oracle.md`, `crates/gcode/` (its reader) and `crates/reference/` (the part it judges 2D
  jobs against, D36). An agent writes them only when the owner
  assigns the work, and then:
  - its session writes no strategy, linking or post code in that milestone, before or after
    the oracle work; an agent that wrote generator code in the milestone cannot take it;
  - the change goes in an oracle-only pull request; the `owner-paths` CI job fails a pull
    request that mixes the oracle's paths with other files, unless the owner labels it
    `oracle-mixed` (D35);
  - every change that relaxes a check or a tolerance ships with a test showing that a defect
    just past the new limit is still reported, and the injected-fault and mutation tests
    still pass;
  - the owner reviews and approves it before it merges, and decides every tolerance value.

  Why: the generator's author must not loosen the checks its own output has to pass, even with
  good reasons; that is what keeps the oracle independent (docs/oracle.md). Oracle work
  packages land before the generator packages they judge.
- Never edit the oracle's paths or move corpus floors downward without owner approval.
  Raising a floor is allowed and encouraged. Changes to `crates/gcode/`, the oracle's reader,
  merge only after the owner's review (`.github/CODEOWNERS`; docs/oracle.md, "Enforcement").
- Do not regenerate goldens you did not intend to change. If `xtask golden` shows unrelated
  diffs, stop and investigate.
- Rebase before you finish. Do not force-push shared branches.

## Before you finish (checklist)

`cargo xtask ci` runs every tool-based item below in one go (the gate CI runs); while iterating,
run the single steps.

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask layers`
- [ ] `cargo xtask wasm-check`
- [ ] `cargo xtask golden` (no unintended diffs; intended diffs reviewed and blessed)
- [ ] `cargo xtask verify-corpus` (no errors, no floor regressions; raise floors you improved)
- [ ] `cargo deny check` (licenses and advisories). New dependencies are recorded in `ATTRIBUTION.md`
      with the license file you read.
- [ ] `cargo xtask assets` (every asset has an `ATTRIBUTION.md` row; no font files; golden rule 8).
- [ ] New behaviour has tests. A crash fix has a regression test.
- [ ] No new 3-axis assumption in a type, format or interface (golden rule 7).
- [ ] No new `HashMap` iteration, `f64::sin`-style calls or wall-clock time in output paths (§10 of
      the architecture). A new dependency that influences output is audited for `std`
      transcendental calls, and the result is recorded in `ATTRIBUTION.md`.
- [ ] Docs changed in place to match the code; no stale text left behind. If this pull request
      closes a milestone, every doc is reviewed against the code (golden rule 6, D40). Status lines of the
      progress docs you changed are updated (golden rule 6).
- [ ] The package's row in `docs/roadmap.md` has ✓, this pull request and the elapsed time in
      its Done column (`✓ #n (N h)`), in the pull request that finishes it, and the count in
      `ROADMAP.md` matches (D38, D39). The pull request description states the elapsed time:
      from starting the package to the pull request being ready.
      Exit criteria are ticked, naming their tests, once the full CI run on `main` passes them.
- [ ] Commit subjects start with the work package ID. The message body says what landed and
      why, the numbers, skipped checks, and what is open. Lasting open items are in the roadmap
      "Open" list or an `owner-question` issue.
