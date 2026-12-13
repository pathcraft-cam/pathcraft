//! `cargo xtask docs`: the bookkeeping in the docs agrees with itself (AGENTS.md, golden rule 6).
//!
//! - `ROADMAP.md` and every file in `docs/` and `docs/guide/` start with
//!   `> **Last reviewed:** <YYYY-MM-DD>`.
//! - The package tables of `docs/roadmap.md` parse (`cargo xtask roadmap` reads them).
//! - `ROADMAP.md` has a milestone table `| Milestone | … | State | Blocked by |` with a row for
//!   every `## Mn` milestone of `docs/roadmap.md` and no other. A State starts with `complete`,
//!   `packages done`, `under way` or `not started`; a milestone that is `complete` or has its
//!   `packages done` has every package done (a ✓ in its Done column or a merged pull request,
//!   as `cargo xtask roadmap` counts them), and one that is `not started` has none done.
//!   On a pull request the check counts the pull request's own package as done for that second
//!   rule ([`Inputs::own`]), so the first package of a milestone sets it `under way` itself and
//!   its merge cannot turn `main` red. Two first packages in one merge-queue batch make the same
//!   one-word change, which git merges without a conflict. The first rule counts only what is
//!   merged or ticked.
//! - Open owner questions: the `Dn` in **(proposed, open: Dn)** markers, in the "Blocked by" lines
//!   of `docs/roadmap.md`, in the "Blocked by" column of `ROADMAP.md` and in its "Owner questions
//!   open" row are the same set, and that row's count matches it.
//! - A question answered by a `Dn:` commit is no longer marked, blocking or listed as open.

use crate::roadmap;
use crate::roadmap::cells;
use crate::roadmap::milestone;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Where the status line may appear: the title, a blank line, then the line.
const STATUS_LINE_WITHIN: usize = 5;
const STATUS_PREFIX: &str = "> **Last reviewed:** ";
const MARKER: &str = "(proposed, open: ";
const OPEN_ROW: &str = "| Owner questions open |";
const TABLE_HEADER: &str = "| Milestone |";
/// The states a milestone has in `ROADMAP.md`; each changes only at a milestone boundary.
const STATES: [&str; 4] = ["complete", "packages done", "under way", "not started"];

pub struct Inputs<'a> {
    /// `ROADMAP.md`, `docs/*.md` and `docs/guide/*.md`: (path, text); they need the status line.
    pub status_docs: &'a [(String, String)],
    /// Every doc searched for markers: (path, text).
    pub marked_docs: &'a [(String, String)],
    pub summary: &'a str,
    pub detail: &'a str,
    /// Question numbers with a `Dn:` commit.
    pub answered: &'a BTreeSet<u32>,
    /// Package ID → merged pull requests ([`roadmap::merged`]).
    pub merged: &'a BTreeMap<String, Vec<u32>>,
    /// The package of the pull request under check (its title's `Mn.k`, a shared change's too),
    /// counted as done for a milestone `not started`; `None` on `main`, in the nightly run and in
    /// the merge queue.
    pub own: Option<&'a str>,
}

/// A row of the milestone table in `ROADMAP.md`.
struct Row {
    state: String,
    blocked_by: BTreeSet<u32>,
}

pub fn check(inp: &Inputs) -> Vec<String> {
    let mut errs = Vec::new();
    for (path, text) in inp.status_docs {
        if !has_status_line(text) {
            errs.push(format!(
                "{path}: no `{STATUS_PREFIX}YYYY-MM-DD` line in its first {STATUS_LINE_WITHIN} lines"
            ));
        }
    }

    let mut marked: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (path, text) in inp.marked_docs {
        for (line, ids) in markers(text) {
            for id in ids {
                marked.entry(id).or_default().push(format!("{path}:{line}"));
            }
        }
    }
    let marked_ids: BTreeSet<u32> = marked.keys().copied().collect();
    let detail_blocked = blocked_by_detail(inp.detail);
    let table = milestone_table(inp.summary).unwrap_or_else(|e| {
        errs.push(e);
        BTreeMap::new()
    });
    let summary_blocked: BTreeMap<String, BTreeSet<u32>> = table
        .iter()
        .map(|(m, r)| (m.clone(), r.blocked_by.clone()))
        .collect();
    let detail_ids: BTreeSet<u32> = detail_blocked.values().flatten().copied().collect();

    match roadmap::parse(inp.detail) {
        Err(e) => errs.push(e),
        Ok(milestones) if !table.is_empty() => {
            errs.extend(states(&milestones, &table, inp.merged, inp.own));
        }
        Ok(_) => {}
    }

    for (m, ids) in &detail_blocked {
        let listed = summary_blocked.get(m).cloned().unwrap_or_default();
        if &listed != ids {
            errs.push(format!(
                "M{m} is blocked by {} in docs/roadmap.md but by {} in ROADMAP.md",
                show(ids),
                show(&listed)
            ));
        }
    }
    for (m, ids) in &summary_blocked {
        if !ids.is_empty() && !detail_blocked.contains_key(m) {
            errs.push(format!(
                "M{m} is blocked by {} in ROADMAP.md but has no \"Blocked by\" line in docs/roadmap.md",
                show(ids)
            ));
        }
    }
    if marked_ids != detail_ids {
        errs.push(format!(
            "open questions: markers name {}, the \"Blocked by\" lines of docs/roadmap.md name {}",
            show(&marked_ids),
            show(&detail_ids)
        ));
    }
    let open = open_row(inp.summary);
    match &open {
        None => errs.push(format!("ROADMAP.md: no `{OPEN_ROW}` row")),
        Some((count, ids)) => {
            let (count, ids) = (*count, ids.clone());
            if count != ids.len() {
                errs.push(format!(
                    "ROADMAP.md: \"Owner questions open\" says {count} but lists {}",
                    show(&ids)
                ));
            }
            if ids != marked_ids {
                errs.push(format!(
                    "ROADMAP.md: \"Owner questions open\" lists {}, the markers name {}",
                    show(&ids),
                    show(&marked_ids)
                ));
            }
        }
    }
    for id in inp.answered {
        if let Some(places) = marked.get(id) {
            errs.push(format!(
                "D{id} has a `D{id}:` commit (answered) but is still marked open at {}",
                places.join(", ")
            ));
        }
        if detail_ids.contains(id) {
            errs.push(format!(
                "D{id} has a `D{id}:` commit (answered) but still blocks a milestone in docs/roadmap.md"
            ));
        }
        if summary_blocked.values().any(|ids| ids.contains(id)) {
            errs.push(format!(
                "D{id} has a `D{id}:` commit (answered) but still blocks a milestone in ROADMAP.md"
            ));
        }
        if open.as_ref().is_some_and(|(_, ids)| ids.contains(id)) {
            errs.push(format!(
                "D{id} has a `D{id}:` commit (answered) but ROADMAP.md lists it as open"
            ));
        }
    }
    errs
}

/// The milestone table's rows against the milestones of `docs/roadmap.md` and their packages.
fn states(
    milestones: &[roadmap::Milestone],
    table: &BTreeMap<String, Row>,
    merged: &BTreeMap<String, Vec<u32>>,
    own: Option<&str>,
) -> Vec<String> {
    let mut errs = Vec::new();
    for m in milestones {
        let Some(row) = table.get(&m.key) else {
            errs.push(format!(
                "ROADMAP.md: no row for M{} in the milestone table",
                m.key
            ));
            continue;
        };
        let state = row.state.to_lowercase();
        let Some(known) = STATES.iter().find(|s| state.starts_with(*s)) else {
            errs.push(format!(
                "ROADMAP.md: M{}'s state `{}` starts with none of: {}",
                m.key,
                row.state,
                STATES.join(", ")
            ));
            continue;
        };
        let open: Vec<&str> = m.open(merged).iter().map(|p| p.id.as_str()).collect();
        if matches!(*known, "complete" | "packages done") && !open.is_empty() {
            errs.push(format!(
                "ROADMAP.md: M{} is `{known}` but {} not done (cargo xtask roadmap)",
                m.key,
                open.join(", ")
            ));
        }
        let done: Vec<&str> = m
            .packages
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| !open.contains(id) || own == Some(*id))
            .collect();
        if *known == "not started" && !done.is_empty() {
            let hint = match own {
                Some(id) if done.contains(&id) => format!(
                    "; this pull request's own package {id} counts as merged, so it sets M{} `under way`",
                    m.key
                ),
                _ => String::new(),
            };
            errs.push(format!(
                "ROADMAP.md: M{} is `not started` but {} done (cargo xtask roadmap){hint}",
                m.key,
                done.join(", ")
            ));
        }
    }
    for m in table.keys() {
        if !milestones.iter().any(|d| &d.key == m) {
            errs.push(format!(
                "ROADMAP.md: M{m} is in the milestone table but has no `## M{m}` in docs/roadmap.md"
            ));
        }
    }
    errs
}

fn show(ids: &BTreeSet<u32>) -> String {
    if ids.is_empty() {
        return "none".to_owned();
    }
    ids.iter()
        .map(|id| format!("D{id}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn has_status_line(text: &str) -> bool {
    text.lines().take(STATUS_LINE_WITHIN).any(|l| {
        l.strip_prefix(STATUS_PREFIX).is_some_and(|rest| {
            let date = rest.as_bytes().get(..10).unwrap_or_default();
            date.len() == 10
                && date.iter().enumerate().all(|(i, b)| match i {
                    4 | 7 => *b == b'-',
                    _ => b.is_ascii_digit(),
                })
        })
    })
}

/// `Dn` numbers in a piece of text: a `D` not preceded by a letter or digit, then digits.
pub fn question_ids(text: &str) -> BTreeSet<u32> {
    let bytes = text.as_bytes();
    let mut ids = BTreeSet::new();
    for (i, b) in bytes.iter().enumerate() {
        if *b != b'D' || (i > 0 && bytes.get(i - 1).is_some_and(u8::is_ascii_alphanumeric)) {
            continue;
        }
        let digits: String = text
            .get(i + 1..)
            .unwrap_or_default()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(n) = digits.parse() {
            ids.insert(n);
        }
    }
    ids
}

/// (1-based line, ids) for each **(proposed, open: …)** marker.
fn markers(text: &str) -> Vec<(usize, BTreeSet<u32>)> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(at) = rest.find(MARKER) {
            let after = rest.get(at + MARKER.len()..).unwrap_or_default();
            let inside = after.split(')').next().unwrap_or_default();
            let ids = question_ids(inside);
            if !ids.is_empty() {
                out.push((n + 1, ids));
            }
            rest = after;
        }
    }
    out
}

fn blocked_by_detail(detail: &str) -> BTreeMap<String, BTreeSet<u32>> {
    let mut out = BTreeMap::new();
    let mut current = None;
    for line in detail.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            current = milestone(h);
        } else if let (Some(m), Some(rest)) = (current.clone(), line.strip_prefix("Blocked by:")) {
            out.insert(m, question_ids(rest));
        }
    }
    out
}

/// The milestone table of `ROADMAP.md`: its State and "Blocked by" columns by milestone.
fn milestone_table(summary: &str) -> Result<BTreeMap<String, Row>, String> {
    let mut lines = summary.lines().skip_while(|l| !l.starts_with(TABLE_HEADER));
    let header = lines.next().map(cells).ok_or_else(|| {
        format!("ROADMAP.md: no milestone table (`{TABLE_HEADER} … | State | Blocked by |`)")
    })?;
    let column = |name: &str| {
        header
            .iter()
            .position(|c| *c == name)
            .ok_or_else(|| format!("ROADMAP.md: the milestone table has no `{name}` column"))
    };
    let (state, blocked) = (column("State")?, column("Blocked by")?);
    let mut out = BTreeMap::new();
    for line in lines.take_while(|l| l.starts_with('|')) {
        let c = cells(line);
        let Some(m) = c.first().and_then(|s| milestone(s)) else {
            continue;
        };
        let row = Row {
            state: c.get(state).copied().unwrap_or_default().to_owned(),
            blocked_by: question_ids(c.get(blocked).copied().unwrap_or_default()),
        };
        if out.insert(m.clone(), row).is_some() {
            return Err(format!(
                "ROADMAP.md: M{m} has a second row in the milestone table"
            ));
        }
    }
    Ok(out)
}

fn open_row(summary: &str) -> Option<(usize, BTreeSet<u32>)> {
    let line = summary.lines().find(|l| l.starts_with(OPEN_ROW))?;
    let value = *cells(line).get(1)?;
    let count = value
        .strip_prefix("**")?
        .split("**")
        .next()?
        .trim()
        .parse()
        .ok()?;
    Some((count, question_ids(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAIL: &str = "\
# PathCraft roadmap

> **Last reviewed:** 2026-10-28 (M2 close)

## M1 — 2.5D core (≈ 4 h)

Blocked by: —

| ID | Work package | h | Done |
|---|---|---|---|
| M1.1 | a | 2 | ✓ #6 |
| M1.2 | b | 2 | |

## M2 — UI (≈ 4 h)

Blocked by: — (package: M2.2 by D49)

| M2.1 | c | 2 | ✓ #7 (1.0 h) |
| M2.2 | d **(proposed, open: D49, #55)** | 2 | |

## M4 — Adaptive (≈ 150 h)

Blocked by: —
";

    const SUMMARY: &str = "\
# PathCraft roadmap

> **Last reviewed:** 2026-10-28 (M2 close)

| Number | Value |
|---|---|
| Owner questions open | **1** (D49: who writes the oracle) |

| Milestone | Scope | State | Blocked by |
|---|---|---|---|
| M1 | core | under way | — |
| M2 | UI | under way | D49 (one package) |
| M4 | adaptive | not started | — |

Per-package progress: `cargo xtask roadmap`.
";

    fn run_with(
        summary: &str,
        detail: &str,
        answered: &[u32],
        merged: &BTreeMap<String, Vec<u32>>,
    ) -> Vec<String> {
        let docs = vec![
            ("ROADMAP.md".to_owned(), summary.to_owned()),
            ("docs/roadmap.md".to_owned(), detail.to_owned()),
        ];
        check(&Inputs {
            status_docs: &docs,
            marked_docs: &docs,
            summary,
            detail,
            answered: &answered.iter().copied().collect(),
            merged,
            own: None,
        })
    }

    fn run(summary: &str, detail: &str, answered: &[u32]) -> Vec<String> {
        run_with(summary, detail, answered, &BTreeMap::new())
    }

    #[test]
    fn consistent_docs_pass() {
        assert_eq!(run(SUMMARY, DETAIL, &[1, 50]), Vec::<String>::new());
    }

    #[test]
    fn missing_status_line_fails() {
        let detail = DETAIL.replace("> **Last reviewed:** 2026-10-28 (M2 close)", "");
        let errs = run(SUMMARY, &detail, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].starts_with("docs/roadmap.md: no"), "{errs:?}");
    }

    #[test]
    fn answered_question_still_marked_fails() {
        let errs = run(SUMMARY, DETAIL, &[49]);
        assert!(
            errs.iter()
                .any(|e| e.contains("still marked open at docs/roadmap.md:19"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("still blocks a milestone in docs/"))
        );
        assert!(
            errs.iter()
                .any(|e| e.contains("still blocks a milestone in ROADMAP"))
        );
        assert!(errs.iter().any(|e| e.contains("lists it as open")));
    }

    #[test]
    fn stale_open_count_fails() {
        let summary = SUMMARY.replace("**1** (D49", "**2** (D49");
        let errs = run(&summary, DETAIL, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].contains("says 2 but lists D49"));
    }

    #[test]
    fn marker_without_blocked_by_fails() {
        let detail = DETAIL.replace("(package: M2.2 by D49)", "");
        let errs = run(SUMMARY, &detail, &[]);
        assert!(
            errs.iter().any(|e| e.contains("markers name D49")),
            "{errs:?}"
        );
        assert!(
            errs.iter().any(|e| e.contains("M2 is blocked by none")),
            "{errs:?}"
        );
    }

    #[test]
    fn complete_milestone_with_an_open_package_fails() {
        let summary = SUMMARY.replace("| M1 | core | under way |", "| M1 | core | complete |");
        let errs = run(&summary, DETAIL, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("M1 is `complete` but M1.2 not done"),
            "{errs:?}"
        );
        // A merged pull request for M1.2 makes it done without a ✓.
        let merged = BTreeMap::from([("M1.2".to_owned(), vec![9])]);
        assert_eq!(
            run_with(&summary, DETAIL, &[], &merged),
            Vec::<String>::new()
        );
        let summary = SUMMARY.replace(
            "| M1 | core | under way |",
            "| M1 | core | Packages done, exit criteria open |",
        );
        let errs = run(&summary, DETAIL, &[]);
        assert!(
            errs.iter().any(|e| e.contains("`packages done` but M1.2")),
            "{errs:?}"
        );
    }

    /// The other direction: a milestone `not started` has no package done, ticked or merged.
    #[test]
    fn a_milestone_not_started_with_a_package_done_fails() {
        // M2.1 is ticked (✓ #7).
        let summary = SUMMARY.replace("| M2 | UI | under way |", "| M2 | UI | not started |");
        let errs = run(&summary, DETAIL, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("M2 is `not started` but M2.1 done"),
            "{errs:?}"
        );
        // A merged pull request counts as done too: M1.1 is ticked, M1.2 merged.
        let summary = SUMMARY.replace("| M1 | core | under way |", "| M1 | core | not started |");
        let errs = run(&summary, DETAIL, &[]);
        assert!(
            errs.iter()
                .any(|e| e.contains("M1 is `not started` but M1.1 done")),
            "{errs:?}"
        );
        let merged = BTreeMap::from([("M1.2".to_owned(), vec![9])]);
        let errs = run_with(&summary, DETAIL, &[], &merged);
        assert!(
            errs.iter()
                .any(|e| e.contains("M1 is `not started` but M1.1, M1.2 done")),
            "{errs:?}"
        );
        // A milestone without a package table (M4) stays `not started`.
        assert!(!errs.iter().any(|e| e.contains("M4")), "{errs:?}");
    }

    /// A pull request's own package counts as done for a milestone `not started`, so the first
    /// package of a milestone fails its own check until it sets the milestone `under way`.
    #[test]
    fn a_pull_request_s_own_package_starts_its_milestone() {
        let detail = format!(
            "{DETAIL}\n## M3 — Next (≈ 2 h)\n\nBlocked by: —\n\n| ID | Work package | h | Done |\n\
             |---|---|---|---|\n| M3.1 | e | 2 | |\n"
        );
        let summary = SUMMARY.replace(
            "| M4 | adaptive |",
            "| M3 | next | not started | — |\n| M4 | adaptive |",
        );
        let docs = |summary: &str| {
            vec![
                ("ROADMAP.md".to_owned(), summary.to_owned()),
                ("docs/roadmap.md".to_owned(), detail.clone()),
            ]
        };
        let none = BTreeMap::new();
        let with = |summary: &str, own: Option<&str>| {
            let docs = docs(summary);
            check(&Inputs {
                status_docs: &docs,
                marked_docs: &docs,
                summary,
                detail: &detail,
                answered: &BTreeSet::new(),
                merged: &none,
                own,
            })
        };
        // No pull request (main, the nightly run): as before.
        assert_eq!(with(&summary, None), Vec::<String>::new());
        // A package of another milestone changes nothing.
        assert_eq!(with(&summary, Some("M1.2")), Vec::<String>::new());
        // M3.1's own pull request with M3 still `not started` is reported, with the remedy.
        let errs = with(&summary, Some("M3.1"));
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("M3 is `not started` but M3.1 done")
                && errs[0].contains("own package M3.1 counts as merged"),
            "{errs:?}"
        );
        // The same pull request with M3 `under way` passes, and so does `under way` with nothing
        // done yet (a shared change's pull request may set it a little early).
        let started = summary.replace("| M3 | next | not started |", "| M3 | next | under way |");
        assert_eq!(with(&started, Some("M3.1")), Vec::<String>::new());
        assert_eq!(with(&started, None), Vec::<String>::new());
        // The done direction counts only what is merged: M3.1's own pull request cannot set M3
        // `packages done`.
        let done = summary.replace(
            "| M3 | next | not started |",
            "| M3 | next | packages done |",
        );
        let errs = with(&done, Some("M3.1"));
        assert!(
            errs.iter()
                .any(|e| e.contains("M3 is `packages done` but M3.1 not done")),
            "{errs:?}"
        );
    }

    #[test]
    fn table_and_milestones_agree() {
        let errs = run(
            &SUMMARY.replace("| M4 | adaptive | not started | — |\n", ""),
            DETAIL,
            &[],
        );
        assert!(errs.iter().any(|e| e.contains("no row for M4")), "{errs:?}");
        let summary = SUMMARY.replace("| M4 |", "| M5 |");
        let errs = run(&summary, DETAIL, &[]);
        assert!(
            errs.iter()
                .any(|e| e.contains("M5 is in the milestone table but")),
            "{errs:?}"
        );
        let errs = run(&SUMMARY.replace("not started", "planned"), DETAIL, &[]);
        assert!(
            errs.iter().any(|e| e.contains("M4's state `planned`")),
            "{errs:?}"
        );
        let errs = run(&SUMMARY.replace("| State |", "| Status |"), DETAIL, &[]);
        assert!(
            errs.iter().any(|e| e.contains("no `State` column")),
            "{errs:?}"
        );
        let errs = run(&SUMMARY.replace("| Milestone |", "| Stage |"), DETAIL, &[]);
        assert!(
            errs.iter().any(|e| e.contains("no milestone table")),
            "{errs:?}"
        );
    }

    #[test]
    fn bad_package_table_fails() {
        let detail = DETAIL.replace("| M1.2 | b | 2 |", "| M1.2 | b | two |");
        let errs = run(SUMMARY, &detail, &[]);
        assert!(
            errs.iter().any(|e| e.contains("M1.2: the estimate `two`")),
            "{errs:?}"
        );
    }

    #[test]
    fn inserted_milestone_is_its_own() {
        let m1b = "## M1b — usability (≈ 4 h)\n\nBlocked by: —\n\n\
                   | M1b.1 | e | 2 | ✓ #8 |\n| M1b.2 | f | 2 | |\n\n## M2 — UI";
        let detail = DETAIL.replace("## M2 — UI", m1b);
        let summary = SUMMARY.replace(
            "| M2 | UI |",
            "| M1b | usability | under way | — |\n| M2 | UI |",
        );
        assert_eq!(run(&summary, &detail, &[]), Vec::<String>::new());
        // M1b's rows count for M1b, not M1: M1b complete fails on M1b.2 alone.
        let complete = summary.replace(
            "| M1b | usability | under way |",
            "| M1b | usability | complete |",
        );
        let errs = run(&complete, &detail, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("M1b is `complete` but M1b.2 not"),
            "{errs:?}"
        );
        // A Blocked by line under M1b is M1b's, not M1's.
        let detail = detail.replace(
            "usability (≈ 4 h)\n\nBlocked by: —",
            "usability (≈ 4 h)\n\nBlocked by: D49",
        );
        let errs = run(&summary, &detail, &[]);
        assert!(
            errs.iter().any(|e| e.contains("M1b is blocked by D49")),
            "{errs:?}"
        );
        assert!(
            !errs.iter().any(|e| e.contains("M1 is blocked")),
            "{errs:?}"
        );
    }

    #[test]
    fn milestone_keys() {
        assert_eq!(milestone("M2 — UI"), Some("2".to_owned()));
        assert_eq!(milestone("M2b — usability"), Some("2b".to_owned()));
        assert_eq!(milestone("M2b.1"), None);
        assert_eq!(milestone("M2bis"), None);
        assert_eq!(milestone("Mx"), None);
    }

    #[test]
    fn question_ids_skip_words() {
        let ids: Vec<u32> = question_ids("D49, #55, AD5, Dn, (D7)")
            .into_iter()
            .collect();
        assert_eq!(ids, vec![7, 49]);
    }
}
