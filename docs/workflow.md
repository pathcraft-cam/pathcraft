# Workflow procedures

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

The procedures that [AGENTS.md](../AGENTS.md) names but does not spell out. AGENTS.md holds the
rules; this file says how to carry out the ones that need steps.

## Owner questions

Open questions for the owner are **issues in the repository's GitHub tracker**, labelled
`owner-question` and titled `Dn: <question>`. Decided rules live only in the tracked docs and
config: questions outside the repo, decisions in the docs.

- **Adding a question:** take the next free ID `Dn`. IDs are never reused; the used ones are in
  `gh issue list --label owner-question --state all` and in the `Dn:` commits. Open the issue
  (`gh issue create --label owner-question`) with recommendation, alternatives and consequences
  in the body. The body opens with a short block the owner can answer from alone (D131): the
  question in one line; two to four lettered options, each in one line, the recommended one
  marked **(recommended)**; what it blocks; what waiting costs; whether the answer can be
  undone later. The reasoning and details follow below it. A question that only asks for a
  value or an approval stays that short. Mark the affected doc text **(proposed, open: Dn)**,
  add `Dn` to the "Blocked by" line of the earliest milestone it blocks in `docs/roadmap.md`
  and to the same milestone's row in `ROADMAP.md`, and list it under "Owner questions open"
  there; `cargo xtask docs` checks that these agree. The commit that opens a question is a
  `chore:` commit, never `Dn:`. Without `gh` access, put the drafted issue in your final message
  and stop; the owner files it.
- **Applying an answer** (one commit, subject `Dn: <summary>`): write the answer into the docs or
  config it governs; remove every marker, the "Blocked by" entries and the "Owner questions open"
  entry (`cargo xtask docs` fails while any is left after a `Dn:` commit exists); close the issue
  with `Closes #<n>` in the commit message; and put the answer, the rejected alternatives and the
  reason in the commit message body. For decisions with safety or legal weight (sender, cutter
  compensation, rapid policy, tolerances, licenses, patents), also keep one or two lines of
  reasoning next to the rule in the doc, so nobody undoes it without seeing why.
- **Oracle issues** (suspected oracle bugs, tolerances that look wrong) are issues labelled
  `oracle`, each with a reproducer (G-code, part, job, command). Only the owner acts on them.
- The repository is public, and so are its issues, `owner-question` and `oracle` ones included;
  an issue names no person and holds nothing from the private companion repositories.

## Companion repositories

Two private repositories hold what does not belong in this one. Both are checked out under
`local/` (gitignored); nothing tracked links into `local/`. A fact the design relies on is
written into the tracked docs (with its reasoning, for safety rules), and an algorithm's sources
go into its `//! Source:` note. Outside contributors without access ask a maintainer. From a
worktree, the main checkout's `local/` is
`"$(git rev-parse --path-format=absolute --git-common-dir)/../local/"`.

### Research notes (D34)

The research behind the design (algorithms and their sources, controller dialect facts such as
`controller-dialects.md`, dependency licences) lives in **`pathcraft-cam/pathcraft-research`**:

```sh
git clone git@github.com:pathcraft-cam/pathcraft-research.git local/research
```

- Cloud agents attach the repository to their session and clone it before work that needs it.
  New facts are committed and pushed there, in a commit whose subject carries the same task ID
  as the PathCraft change that uses them.
- Without access, an agent writes the facts and their sources into the commit message of the
  PathCraft change, and says in the pull request that they still have to be copied into the
  research repository.
- The black-box comparisons with other programs (D81, D85) live there as well: the harness
  that runs them, on demand and never on a schedule or in this repository's CI, and the findings
  written in our own words. No other program's output is committed, there or here. The
  repository stays private, because the harness drives copyleft programs.

### Corpus files (D50)

Real CAD files that cannot be generated in code (the STEP files of M3) live in
**`pathcraft-cam/pathcraft-corpus`**, never in this one:

```sh
git clone git@github.com:pathcraft-cam/pathcraft-corpus.git local/corpus
```

- It holds the STEP files of NIST's MBE PMI test cases CTC, FTC and STC (33 files, AP203 and
  AP242, exported by several CAD programs; NIST: "can be used without any restrictions", with an
  acknowledgement in its README). HTC and MTC are not included: NIST publishes no STEP files for
  them.
- It also holds parts the owner made and released under CC0 (`step/owner/`), each as handed
  over.
- PathCraft uses it at the commit pinned in `xtask/src/step_corpus.rs` (`PIN`).
  `cargo xtask step-corpus` clones it into `local/corpus` when that is missing, fetches the
  pinned commit when the checkout lacks it, checks every file against the pinned commit's
  `SHA256SUMS` before use, and then imports every STEP file (at least `MIN_IMPORTED` import,
  every failure an import error). Without access to the repository `cargo xtask ci` names the
  gate as not run; the merge queue and the full check on `main` read it with a read-only deploy
  key (the secret `CORPUS_DEPLOY_KEY`) and fail when it does not run (D80). Files are only
  added, never changed or removed, so old pins keep working.
- Its `ATTRIBUTION.md` has a row per source, under golden rule 8: no vendor sample files.
- The parts that can be generated in code live in `corpus/`
  ([corpus/README.md](../corpus/README.md)).

## Fuzzing

`fuzz/` holds the `cargo fuzz` (libFuzzer) targets for everything that reads untrusted bytes
(golden rule 3): the G-code reader, the STL, DXF, SVG, 3MF and STEP imports, the
single-line font readers (SVG fonts and Hershey fonts, with the text layout), and the job, machine
and tool library loaders. Each target calls the entry point the engine calls, with the default
limits. The crate is not a workspace member: it needs a nightly toolchain and compiles libFuzzer
(C++), so no build, test or release touches it and `cargo xtask ci` does not run it.

```sh
rustup toolchain install nightly --profile minimal
cargo +nightly install cargo-fuzz --locked
cargo xtask fuzz                      # every target, 15 minutes each, one per core
cargo xtask fuzz --minutes 5 step     # one target
cargo xtask fuzz --hours 24 --jobs 10 # the release run (M5 exit criterion): 24 h on every target
```

- **Seeds** are checked in under `fuzz/seeds/<target>/`: copies of corpus parts, corpus jobs,
  golden programs and library machines, and files generated in code by the tests named
  `the_fuzz_seeds_are_current` (`PATHCRAFT_BLESS=1` rewrites those). What a run adds goes to
  `fuzz/corpus/`, which is not tracked. A new seed is a file PathCraft generated or already
  holds, never one from outside (golden rule 8).
- **Findings** are files in `fuzz/artifacts/<target>/`: `crash-…` (a panic), `oom-…` (an input
  that needs more than the memory cap: an allocation sized by input) and `timeout-…` (an input
  slower than the time cap). The run goes on past them, lists them at its end and fails; the
  caps are constants of `xtask/src/fuzz.rs`.
- **A finding is fixed** with its regression test in the crate's own tests (golden rule 3):
  shrink it with `cargo +nightly fuzz tmin <target> <file>`, find the cause, write a small
  synthetic test that fails before the fix. A finding in the oracle's paths (`crates/gcode`
  above all) is not fixed by the session that found it: it becomes an `oracle` issue with the
  shrunk input, the target and the stack.

## Releases

A release is a tag `v<version>` on a commit of `main` whose `Cargo.toml` carries that version
(`[workspace.package]`); the tag starts `.github/workflows/release.yml`, and nothing else does.
Pushing the tag and publishing the release are the owner's steps.

- **What is built.** Linux x86_64: the `.deb` and the portable zip, on Ubuntu 22.04, because the
  `.deb` depends on the glibc its executables were linked against and 2.35 is the oldest
  supported (the job fails on a newer one). Windows x86_64: the per-user NSIS setup and the
  portable zip. Each is `cargo xtask package`, which reads every package back before it counts
  as built (its module docs). The AppImage and the macOS packages are not released
  ([roadmap](roadmap.md), "Open"); nothing is signed (v1.0 ships unsigned).
- **Reproducible.** Every platform is built twice, on two runners, from the tagged commit and
  `Cargo.lock` with no cache, and `.github/release/compare.sh` fails the run unless the two sets
  of packages are the same bytes. `SOURCE_DATE_EPOCH` is the time of the tagged commit: the
  packages carry it in place of the build time (`xtask/src/package/stamp.rs`), and the zip
  holds no time at all. The same command with the same `SOURCE_DATE_EPOCH` gives the same
  packages locally.
- **Upgrade.** `.github/release/upgrade-deb.sh` and `upgrade-nsis.ps1` install the previous
  published release's package, install the new one over it, check the installed version and that
  the installed CLI runs from an empty directory, and uninstall without leftovers. Before the
  first release there is no previous package: the new one is installed fresh and over itself, and
  the run warns that no upgrade was tested.
- **The release.** Only when the comparison and both upgrade tests pass, the first builder's
  four packages and `SHA256SUMS` are attached to a **draft** release. The owner reads it, checks
  a download against `SHA256SUMS`, and publishes. A failed run attaches nothing; fix the cause
  on `main` and tag a new version, or delete the tag and push it again while no release was
  published.
- **Rehearsal.** A tag of the current version on any commit (say `v0.0.0`) runs everything and
  ends in a draft, which is deleted afterwards together with the tag.
- The workflow's actions are pinned by commit (its `release` job can write to the repository),
  and it installs the cargo-packager version that `cargo xtask package` checks for.

## Merge queue

The full gate runs once per batch of pull requests in `.github/workflows/queue.yml` (D80), not
on each pull request; a ready pull request's own CI is the quick check. The owner's
`merge-queue` label is the approval, and the queue merges a green batch itself (D83): approving
reviews do not work when every pull request comes from the owner's account, and GitHub's own
merge queue is not set up for this repository yet (`docs/roadmap.md`, Open). A ruleset on `main`
blocks force pushes and restricts deletion, with repository admins on its bypass list (D126); it
requires no review, and `CODEOWNERS` stays advisory while `owner-paths` enforces the oracle split.
`ci.yml` also runs on GitHub's `merge_group` event: the same parts of the full gate, selected
the same way (D111.7), on the merge group's commit, and the check `gate`, which is green only
when every selected job passed and, on a ready pull request, when the quick check passed. Once
the ruleset turns the merge queue on, it requires `gate` and `owner-paths`, which also reports
on a merge group. The label queue below is
retired (D129): `queue.yml` starts no batch, and pull requests are merged by hand until the
ruleset turns the merge queue on. Its labels:

| Label | Set by | Meaning |
|---|---|---|
| `merge-queue` | the owner | approved: test it and merge it when its batch passes |
| `queue-single` | the queue | it failed in a batch of several; it is tested alone next, before any batch |
| `queue-passed` | the queue | its batch passed: the queue merged it, or the owner merges it by hand when it changes `.github/workflows/` |
| `queue-failed` | the queue | tested alone, it failed the full gate |

How the owner uses it:

1. **Approve:** add `merge-queue` to a pull request that is ready and whose checks
   `gates (ubuntu-24.04)` and `owner-paths` are green (`owner-paths` is green on a mixed pull
   request once the owner labels it `oracle-mixed`, D35). A pull request whose checks are still
   running or red is left out (the run summary says why). The label may come early: the queue
   starts again when the pull request's CI run ends, and takes it once `gates (ubuntu-24.04)`
   is green (D96).
2. Nothing else. The queue merges up to 5 labelled pull requests, in the order they were
   labelled, onto `main` in the runner and runs the full gate on the result, as seven jobs side
   by side that each re-create that merged tree and check it is the same one (D96): the parts
   of `cargo xtask ci` (`--part checks`, `golden`, `corpus`, and `cargo test` in three parts by
   test binary and, within the engine's unit tests, by module, `test-a`, `test-b` and `test-c`)
   and cargo deny. The batch is green only when
   all seven passed. A green batch lands whole, in one push: the queue re-creates the same
   merges of the same heads onto the batch's
   base, checks that the tree is the one it tested, and pushes it to `main` without force, so
   `main` gets exactly the tested tree or nothing; GitHub then shows each pull request merged.
   Each one carries the commit status `merge-queue` (`batch <run> base <main> prs <numbers>`), a
   comment and `queue-passed`. Nothing lands, and the batch stays in the queue, when:
   - `main` moved meanwhile (the push is rejected): the next run tests it on the new `main`;
   - a pull request was closed or pushed to after testing: that one leaves the queue;
   - the re-created tree differs, or the push is refused otherwise: the run fails and the queue
     waits for the owner;
   - a pull request changes `.github/workflows/`, which the workflow's token may not push: that
     one gets `queue-passed` and the owner merges it by hand with its tested head.

   A pull request that does not merge cleanly in the runner is dropped with a comment and loses
   its label.
   A batch runs only the jobs its change can affect (D111.7; `cargo xtask affected` maps the
   files that differ between the batch's base and its merged tree): the test parts for the changed packages and every package that depends
   on them, golden and corpus only when code or data that shapes output changed, cargo deny only
   when everything is selected, and `checks` always, so a documentation-only batch runs `checks`
   alone. The lockfile, any `Cargo.toml`, the toolchain and build configuration, `.github/`,
   `xtask/` and every unknown path select everything, and data no test is known to read selects
   every package's tests. A job the selection skips passes; a test part passes only when the
   packages it tested cover the selection the report recomputes. The rules, the
   output-shaping set and the data directories are in `xtask/src/affected.rs`.
3. A batch is red as soon as one of the seven jobs fails: the run stops the others and reports at
   once. A red batch of several gives each pull request `queue-single`, and the following runs
   test them one at a time; nothing is needed from the owner. A pull request with
   `queue-failed` needs a fix: once its checks are green again, add `merge-queue`.
4. **Decline:** close the pull request, or remove its label and say why in a comment.

The queue pushes with the workflow's token, so its landings start no push run of `ci.yml`, and
need none: `main`'s tree is then the tree the full gate passed for what its batches changed. The
nightly run of `ci.yml` runs the full gate in full on `main` when `main` moved since the last
green nightly run, as the safety net for what a selection missed; a red one opens or updates the
issue "Nightly full CI is red on main". A pull request
the owner merges by hand starts the push run, which skips its full check only while every merge
since a batch's base came from that one tested batch (`cargo xtask queue gated`); a merge from
outside the batch in between, a head pushed after testing, or a second batch on the same base
runs the full gate again, and a partly merged batch still counts as gated.

The queue starts when `merge-queue` or `queue-single` is added, when the CI run of a labelled pull request ends
with a green `gates (ubuntu-24.04)` (D96), and by hand (Actions → queue → Run workflow, on
`main`). After reporting a batch, a run starts the next one, which takes the next batch while
labels remain. A start while a batch runs waits for it; of several waiting starts GitHub keeps
the newest, which loses nothing, because every run picks its batch from the labels and checks as
they are when it starts. A CI run that ends for a pull request without a queue label, or with a
red check, starts a run that ends in its first step without building anything, unless another
pull request carries a queue label: then it selects, because it may have replaced that one's
waiting start.

## Worktrees

Local agents each work in their own git worktree on their own branch, never in a checkout
another agent uses: `git worktree add ../pathcraft-<ID> -b <ID>-<slug>`. Each worktree has its
own `target/`; remove it when the branch has merged. Local worktrees share branches, so a second
agent sees a claim at once. A cloud agent has its own container and checkout and needs none.
Bring in the latest `main` before you finish.

## Claude Code settings

`.claude/settings.json` is shared by everyone who runs Claude Code here:

- it allows the read-only and gate commands (`cargo xtask`, `cargo test`, `git log`, …) without
  a prompt;
- it asks before any edit to the oracle's paths, `.github/CODEOWNERS` or the `owner-paths`
  workflow, so an owner-assigned oracle session still works but no other session changes them
  unnoticed (AGENTS.md, "Parallel agents"), and before a force-push or a push to `main`;
- it does not ask before `cargo xtask golden --bless`: a bless only rewrites the branch's own
  goldens, which the pull request's review and the `golden` gate check, and a prompt there
  stalls unattended cloud sessions;
- a hook formats every edited `.rs` file with `rustfmt` (`.claude/hooks/fmt.sh`).

Personal additions go in `.claude/settings.local.json` (gitignored).
