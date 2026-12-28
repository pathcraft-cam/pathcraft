# AGENTS.md — working on PathCraft

PathCraft is an MIT OR Apache-2.0, pure-Rust, multi-axis CAM program for CNC mills and routers. It
turns parts (STL, 3MF, STEP, DXF/SVG) into **verified** G-code, and runs as a desktop app, a CLI and
an MCP server. v1.0 machines in 3 axes; the 4th axis follows in M6 and M7. Read this file fully
before your first change. The design is in [docs/architecture.md](docs/architecture.md), the status
in [ROADMAP.md](ROADMAP.md), and the procedures this file only names (owner questions, the companion
repositories, worktrees) in [docs/workflow.md](docs/workflow.md). This file is the only rule set
that applies here; PathCraft shares no code or standards with the ArtCraft apps that inspired its
layout.

The name is **PathCraft** in user-facing text and **pathcraft** in machine names (crates,
binaries, files, schema ids).

## Golden rules

1. **Never emit unsafe G-code.** This outranks feature work. Every program must pass the
   verifier (`oracle/`). Every preamble explicitly sets units, plane and absolute mode. There is no
   flag to skip verification, and none may be added.
2. **Never fail silently.** Unreachable regions become warnings with locations. Unsupported
   parameters, geometry, tool axes or dialect features return errors. Never skip, clamp or drop
   anything without a diagnostic.
3. **Never crash.** A malformed input file (STL, DXF, SVG, STEP, G-code, job, machine, tool) or a
   bad CLI or MCP parameter produces an error the user or agent can act on, never a panic.
   - No panics in non-test code (clippy denies `unwrap`, `expect`, `panic!` and the like) and no
     `unsafe`. Unfinished features return an "unsupported" error.
   - **Input-derived numbers are hostile.** Use `get()` instead of `[i]`/`[a..b]` when the
     position comes from a file, a parameter or arithmetic on them; use checked or saturating
     arithmetic for counts, lengths and offsets; reject NaN and infinite coordinates at the
     boundary; cap allocations sized by input.
   - Bound recursion and iteration (offset trees, B-rep topology, canned cycles); cyclic input is
     an error. Handle lock poisoning; thread joins are `Result`s.
   - Native front ends catch an escaped panic around command dispatch as an `internal_panic`
     error. A caught panic never writes G-code. The guard is a safety net, not a licence, and
     does not exist on wasm.
   - Every crash fix ships with a small synthetic regression test that panicked before the fix.
4. **Tests are the gate.** Every change comes with tests. Golden G-code files live in
   `tests/golden`. Corpus results may only improve: raise floors, never lower them.
5. **Clean-room and license hygiene.**
   - Implement from papers, textbooks and public specs. Each algorithm module starts with a
     `//! Source:` note naming what it implements (paper, book chapter, spec section).
   - Never read the source code of copyleft CAM or firmware projects (e.g. FreeCAD CAM,
     OpenCAMLib, hronn, GRBL, grblHAL, FluidNC, LinuxCNC, Marlin, PyCAM, CAMotics, Kiri:Moto,
     libactp). Reading controller *documentation* for dialect behaviour is fine, and so is the
     public user documentation of any CAM program. Software under an OSI-approved licence,
     copyleft included, may be run as a black box to compare its output with ours on our own
     parts (D81, D85): it runs as a separate program, no PathCraft crate depends on it, and its
     source is never read, not even the files its installation puts on disk. Commercial, trial
     and source-available programs only through the owner, one program at a time, after a check
     of its licence. Nothing of another program (output, screenshots, text, tables, defaults) is
     committed; findings are written in our own words.
   - Every crate is `MIT OR Apache-2.0`. Contributions come under the same terms with the
     clean-room statement of [CONTRIBUTING.md](CONTRIBUTING.md); no CLA, no sign-off (D31).
   - Only permissive dependencies (MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, Unicode-3.0; no
     copyleft), preferably available under MIT. Verify the licence from its actual licence file,
     not memory or the `license` field, and record it in `ATTRIBUTION.md`; mark an Apache-2.0-only
     dependency there, because it binds MIT recipients too. One exception: **MPL-2.0**, whose
     copyleft covers only its own files, is allowed for a dependency used **unmodified** from
     crates.io; `ATTRIBUTION.md` marks it, and a binary release names where its source is. A
     change to an MPL file is never made here (it would have to be published under MPL).
     Font data (rule 8) has two more: the **Hershey Fonts notice** and **OFL-1.1**, for the
     font files D153 names, committed **unmodified** with their notice or `OFL.txt` (D153).
6. **Docs hold what the code cannot say; git keeps the history.** Docs record decisions (Dn) and
   their reasons, constraints and invariants, formats and protocols, layers, safety rules and the
   plan. A pull request edits a doc only when it changes one of these; UI and behaviour details
   live in tests and `//!` module docs, and a doc points to them instead of repeating them. Docs
   describe the present: no devlog, no revision history, no "no longer" or "now". The record of a
   change is its commit message: what landed and why, measured numbers (corpus coverage, runtimes,
   test counts), skipped checks, what is still open. Open items that outlive your branch go into
   the "Open" list of [docs/roadmap.md](docs/roadmap.md), or into an owner question. Keep the tree
   building at every step. [ROADMAP.md](ROADMAP.md) and every file in `docs/` start with
   `> **Last reviewed:** <date> (<occasion>)`, the day the whole doc was last checked against the
   code; an edit does not touch it (`git log` says when a doc changed). Package progress is not
   typed into the docs: `cargo xtask roadmap` derives it from the merged pull requests. The pull
   request that finishes a milestone's last package fills the milestone's Done column, updates
   `ROADMAP.md`, reviews every one of these docs against the code, fixes what is stale and
   updates the line (D40). `cargo xtask docs` checks the bookkeeping.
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
     Never commit screenshots of other CAM programs.
   - Every asset (icon, image, machine or tool data, corpus part) is original, public domain /
     CC0, or under a licence that allows redistribution (no NC/ND), with a row in
     `ATTRIBUTION.md` in the same change. Prefer art and sample parts generated in code.
   - **Fonts are never committed**, with two exceptions: egui's bundled fonts (D45) and the
     single-line SVG fonts of D153, the nine Hershey fonts (under the Hershey Fonts notice: the
     acknowledgements of Dr. A. V. Hershey and James Hurt ship with them, and they are never
     converted to the U.S. NTIS format) and those of the nine EMS fonts whose upstream font's own
     licence file confirms OFL-1.1, with that file's copyright lines and Reserved Font Names in
     `ATTRIBUTION.md` and a filled-in `OFL.txt` beside them (D163); each file unmodified with its
     `ATTRIBUTION.md` row. Every other font is a build input outside the
     repository (`PATHCRAFT_FONTS_DIR`). An engraving operation that needs a missing font
     returns an error.

## Where things are

- Layers: a crate depends only on lower ones (`cargo xtask layers` enforces it; table in
  architecture §2). The oracle depends only on geom, mesh, tool, kin and gcode, the reference
  only on geom, mesh, job and tool, and neither on a generator crate (strategy, linking, post).
  `crates/gcode` depends on geom only. L0–L5 and L4½ build for `wasm32-unknown-unknown`: no
  `std::fs`, no threads, no C build dependencies. Nothing below L6 uses egui, eframe, winit or
  rfd.
- Add an operation: `crates/strategy/src/<op>/`, an `OpKind` variant in `crates/job`, a corpus
  entry. A command: `crates/engine/src/commands/<area>.rs`, registered, with `docs()` examples
  (they run as tests). A controller: a `Dialect` in `crates/post/src/dialects/` with golden
  tests. Rotary machines: a kinematic chain in `machines/*.json`; new joint kinds in `crates/kin`.
- Check a G-code file: `pathcraft-cli verify file.nc --job job.json`.
- Why something is the way it is: `git log -S '<text>'` or `git blame` on the doc line. The
  research behind an algorithm: its `//! Source:` note and the research repository
  ([docs/workflow.md](docs/workflow.md#companion-repositories)).
- Text marked **(proposed, open: Dn)** is not decided yet.

## Picking work

1. Take the earliest unfinished milestone in `docs/roadmap.md` whose "Blocked by" line is empty,
   and a package (`Mn.k`) nobody has claimed: no open pull request has the ID in its title and no
   branch carries it (`git branch -a --list '*<ID>*'`). Claim it with a **draft pull request**
   titled `<ID>: <summary>` on your first commit (without GitHub: your branch `<ID>-<slug>`).
   Drafts run no CI; mark the pull request ready for review once `cargo xtask ci --quick` and
   the tests of the crates you changed pass locally. CI on a ready pull request runs the quick
   check, which must be green. The full gate (the full `cargo xtask ci` with the STEP corpus,
   and cargo deny) runs once in GitHub's merge queue, which lands a green merge group itself
   once the owner has added each pull request to it (D80, D83, D129;
   [docs/workflow.md](docs/workflow.md#merge-queue)); pull requests that change
   `.github/workflows/` go through it too (D140). `main` runs the full set again after a push
   the merge queue did not land. **A red `main` comes first:**
   while CI on `main` fails, the next work is the fix (a `chore:` pull request), and no package
   starts from the red commit.
   When every open package of a milestone waits on the owner, a package of the next milestone
   that does not depend on them may start (D41); free packages of the earlier one come first.
2. **One pull request per work package** (D32); combine only what cannot be reviewed apart, and
   say why. Shared changes (`geom`, `job`, `ir`, the strategy output) go first in their own small
   pull request whose commit body starts with `Shared change:`. The next package starts from the
   latest `main`, never on top of a merged branch.
3. Do not build on text marked **(proposed, open: Dn)**; work that depends on it is blocked.
4. Prefer work that moves a corpus metric or unblocks another item.

## Owner questions

**Ask the owner, never decide yourself:** anything in the oracle's paths or the tolerances;
moving to the next stage; licences outside the allowlist; patents; a file format or schema
version change (additive changes before v1.0 excepted, D27); the golden rules and other safety
rules; spending money; pushing to `main`; destructive git operations (force-push, history
rewrites, deleting branches you did not create); anything these rules do not cover. A question
is an `owner-question` issue titled `Dn: <question>`; stop that work until it is answered. A
suspected oracle bug or wrong tolerance is an `oracle` issue with a reproducer, never an edit.
How to file and apply them: [docs/workflow.md](docs/workflow.md#owner-questions).

## Parallel agents

- **The oracle stays independent** (D33). Its paths are `oracle/` (with `tolerances.json`),
  `docs/oracle.md`, `crates/gcode/` (its reader) and `crates/reference/` (the part it judges 2D jobs
  against, D36), and their guards `.github/CODEOWNERS` and `.github/workflows/owner-paths.yml`. An
  agent writes them only when the owner assigns the work, and then: its session writes no strategy,
  linking or post code in that milestone, before or after; the change goes in an oracle-only pull
  request (the `owner-paths` job fails a mixed one unless the owner labels it `oracle-mixed`, D35);
  a change that relaxes a check or tolerance ships with a test that a defect just past the new limit
  is still reported; the owner approves it and decides every tolerance value. Why: the generator's
  author must not loosen the checks its own output has to pass, even with good reasons. Oracle
  packages land before the generators they judge.
- Never move a corpus floor downward without owner approval; raising one is encouraged.
- Do not regenerate goldens you did not intend to change. If `xtask golden` shows unrelated
  diffs, stop and investigate.
- Work in your own checkout or worktree, one strategy per agent in its own module. Do not
  force-push shared branches.

## Commits

Every commit subject starts with its package ID (`M0.4: facing strategy`); pull request titles
carry it too. An owner answer uses the question ID (`D6: …`); work outside any package uses
`chore:`. The body says what landed and why, the numbers, the gates you skipped and what is open.
No `Signed-off-by:` (D31); an agent adds its `Co-Authored-By:` trailer. A pull request's
description opens with three lines for the owner (D131): what it changes, why, and the risk; the
record (numbers, skipped gates, open items, elapsed time) follows below them.

## Before you finish

- [ ] `cargo xtask ci --quick` and the tests of the crates you changed pass locally, and the
      ready pull request's quick check is green. The full gate, the full `cargo xtask ci` (fmt,
      clippy, tests, `layers`, `wasm-check`, `assets`, `docs`, `golden`, the floors,
      `verify-corpus`, `step-corpus`) and cargo deny, runs once in the merge queue, which merges
      the pull request when its merge group passes (D80, D83, D129). Bless golden diffs only
      after reviewing them; raise the floors you improved (`cargo xtask floors --raise`).
- [ ] New behaviour has tests; a crash fix has a regression test.
- [ ] A new dependency: licence file read and recorded in `ATTRIBUTION.md`; if it influences
      output, audited for `std` transcendental calls (architecture §10).
- [ ] No new 3-axis assumption in a type, format or interface (rule 7).
- [ ] Docs changed only where the change alters a decision, format, rule, invariant or the plan
      (rule 6). A pull request that closes a milestone reviews every doc (D40).
- [ ] The pull request's description gives the elapsed time from starting the package to the
      pull request being ready (D39). A package's pull request leaves `docs/roadmap.md` and
      `ROADMAP.md` alone unless it changes the plan; the pull request that closes the milestone
      sets each row's `✓ #n (N h)` in the Done column (D38). Exit criteria are ticked, naming
      their tests, once the full CI run on `main` passes them.
