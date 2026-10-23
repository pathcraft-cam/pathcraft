# pathcraft devlog

The devlog is a directory of entry files, one per finished task. Nobody edits a shared file, so
parallel branches never conflict on the log.

| What | Where | Rule |
|---|---|---|
| Log entries | `log/YYYY-MM-DD-<ID>-<slug>.md` | One file per task, written by the agent that did it. Never edited afterwards except to fix errors. File names sort chronologically. |
| Claims (work in progress) | `log/claims/<ID>.md` | Agent name, date, branch. Committed before work starts, deleted in the commit that finishes the package. |
| Oracle issues for the owner | `log/oracle-issues/YYYY-MM-DD-<slug>.md` | Suspected oracle bug or wrong tolerance, with a reproducer. Only the owner closes one (by deleting it, noting the fix in a log entry). |

`<ID>` is the work package ID from [docs/roadmap.md](../docs/roadmap.md) (e.g. `M0.4`), or
`chore` for work outside any package.

## Entry template

```markdown
# YYYY-MM-DD — <ID>: <title>

Agent: <name>. Branch: <branch>.

**Landed**
- ...

**Numbers**
- Tests: ... Corpus coverage: ... Runtimes: ...

**Shared change** (only if geom, job or ir changed)
- ...

**Skipped checks** (only while M0.1 is unfinished)
- ...

**Open**
- ...
```
