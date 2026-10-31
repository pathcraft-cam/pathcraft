//! `cargo xtask docs`: the bookkeeping in the docs agrees with itself (AGENTS.md, golden rule 6).
//!
//! - `ROADMAP.md` and every file in `docs/` start with `> **Last reviewed:** <YYYY-MM-DD>`.
//! - Open owner questions: the `Dn` in **(proposed, open: Dn)** markers, in the "Blocked by" lines
//!   of `docs/roadmap.md`, in the "Blocked by" column of `ROADMAP.md` and in its "Owner questions
//!   open" row are the same set, and that row's count matches it.
//! - A question answered by a `Dn:` commit is no longer marked, blocking or listed as open.
//! - Package counts claimed in `ROADMAP.md` ("17 of 18 packages", "all 8 packages",
//!   "complete (12 packages)") match the Done column of `docs/roadmap.md`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Where the status line may appear: the title, a blank line, then the line.
const STATUS_LINE_WITHIN: usize = 5;
const STATUS_PREFIX: &str = "> **Last reviewed:** ";
const MARKER: &str = "(proposed, open: ";
const OPEN_ROW: &str = "| Owner questions open |";

pub struct Inputs<'a> {
    /// `ROADMAP.md` and `docs/*.md`: (path, text); they need the status line.
    pub status_docs: &'a [(String, String)],
    /// Every doc searched for markers: (path, text).
    pub marked_docs: &'a [(String, String)],
    pub summary: &'a str,
    pub detail: &'a str,
    /// Question numbers with a `Dn:` commit.
    pub answered: &'a BTreeSet<u32>,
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
    let summary_blocked = blocked_by_summary(inp.summary);
    let detail_ids: BTreeSet<u32> = detail_blocked.values().flatten().copied().collect();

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

    let packages = packages(inp.detail);
    for (m, done, total) in package_claims(inp.summary) {
        match packages.get(&m) {
            None => errs.push(format!(
                "ROADMAP.md claims {done} of {total} packages for M{m}, docs/roadmap.md has no M{m} packages"
            )),
            Some(&(d, t)) if (d, t) != (done, total) => errs.push(format!(
                "ROADMAP.md claims {done} of {total} packages for M{m}, docs/roadmap.md has {d} of {t} done"
            )),
            Some(_) => {}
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

/// A milestone key without the `M`: digits, then at most one lowercase letter for a milestone
/// inserted between two others (`2b`, after `2`). Returns the key and the rest of `s`.
fn milestone_key(s: &str) -> Option<(String, &str)> {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let letter = s
        .get(digits..)?
        .chars()
        .next()
        .filter(char::is_ascii_lowercase)
        .map_or(0, |_| 1);
    let key = s.get(..digits + letter)?;
    // Not the start of a longer word ("M2bis", "M3x4").
    let rest = s.get(digits + letter..)?;
    if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    Some((key.to_owned(), rest))
}

/// The milestone of a `## Mn ` heading or a `| Mn |` cell (`2`, `2b`); `None` for a package
/// ID (`Mn.k`).
fn milestone(s: &str) -> Option<String> {
    let (key, rest) = milestone_key(s.strip_prefix('M')?)?;
    if rest.starts_with('.') {
        return None;
    }
    Some(key)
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

fn cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn blocked_by_summary(summary: &str) -> BTreeMap<String, BTreeSet<u32>> {
    let mut out = BTreeMap::new();
    for line in summary.lines().filter(|l| l.starts_with("| M")) {
        let c = cells(line);
        if let (Some(m), Some(last)) = (c.first().and_then(|s| milestone(s)), c.last()) {
            out.insert(m, question_ids(last));
        }
    }
    out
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

/// Per milestone: (packages done, packages), from the `| Mn.k |` rows and their Done column.
fn packages(detail: &str) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for line in detail.lines().filter(|l| l.starts_with("| M")) {
        let c = cells(line);
        let Some(id) = c.first() else { continue };
        let Some((m, k)) = id.strip_prefix('M').and_then(|s| s.split_once('.')) else {
            continue;
        };
        let (Some((m, "")), true) = (
            milestone_key(m),
            !k.is_empty() && k.chars().all(|ch| ch.is_ascii_digit()),
        ) else {
            continue;
        };
        let entry = out.entry(m).or_default();
        entry.1 += 1;
        if c.last().is_some_and(|d| d.starts_with('✓')) {
            entry.0 += 1;
        }
    }
    out
}

/// (milestone, done, total) for each package count `ROADMAP.md` states about a milestone.
fn package_claims(summary: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut rest = summary;
    while let Some(at) = rest.find('M') {
        let tail = rest.get(at..).unwrap_or_default();
        rest = rest.get(at + 1..).unwrap_or_default();
        let before = summary.len() - tail.len();
        if before > 0
            && summary
                .as_bytes()
                .get(before - 1)
                .is_some_and(u8::is_ascii_alphanumeric)
        {
            continue;
        }
        let Some(m) = milestone(tail) else { continue };
        // The clause about this milestone: up to a separator or the next milestone.
        let body = tail.get(1 + m.len()..).unwrap_or_default();
        let end = body.find(['.', ';', '|', '·', 'M']).unwrap_or(body.len());
        if let Some((done, total)) = claim(body.get(..end).unwrap_or_default()) {
            out.push((m, done, total));
        }
    }
    out
}

/// "17 of 18 packages", "all 8 packages", "complete (12 packages)".
fn claim(clause: &str) -> Option<(usize, usize)> {
    let words: Vec<&str> = clause.split_whitespace().collect();
    let at = words.iter().position(|w| w.starts_with("packages"))?;
    let number = |i: usize| -> Option<usize> {
        words
            .get(i)?
            .trim_start_matches('(')
            .trim_start_matches("**")
            .trim_end_matches("**")
            .parse()
            .ok()
    };
    let total = number(at.checked_sub(1)?)?;
    let word = |i: Option<usize>| i.and_then(|i| words.get(i)).copied();
    match word(at.checked_sub(2)) {
        Some("of") => Some((number(at.checked_sub(3)?)?, total)),
        Some("all" | "complete") => Some((total, total)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAIL: &str = "\
# PathCraft roadmap

> **Last reviewed:** 2026-10-28 (M2 close)

## M1 — 2.5D core

Blocked by: —

| ID | Work package | h | Done |
|---|---|---|---|
| M1.1 | a | 2 | ✓ #6 |
| M1.2 | b | 2 | |

## M2 — UI

Blocked by: — (package: M2.2 by D49)

| M2.1 | c | 2 | ✓ #7 (1.0 h) |
| M2.2 | d **(proposed, open: D49, #55)** | 2 | |
";

    const SUMMARY: &str = "\
# PathCraft roadmap

> **Last reviewed:** 2026-10-28 (M2 close)

M1 under way: 1 of 2 packages in · M2: 1 of 2 packages

| Owner questions open | **1** (D49: who writes the oracle) | counted |

| M1 | core | ≈ 1 h | — |
| M2 | UI | ≈ 1 h | D49 (one package) |
";

    fn run(summary: &str, detail: &str, answered: &[u32]) -> Vec<String> {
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
        })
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
    fn stale_package_count_fails() {
        let summary = SUMMARY.replace("M1 under way: 1 of 2", "M1 under way: 2 of 2");
        let errs = run(&summary, DETAIL, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("claims 2 of 2 packages for M1"),
            "{errs:?}"
        );
    }

    #[test]
    fn claims_in_their_forms() {
        assert_eq!(claim(" under way: 17 of 18 packages in "), Some((17, 18)));
        assert_eq!(claim(": all 8 packages in"), Some((8, 8)));
        assert_eq!(claim(" complete (12 packages): workspace"), Some((12, 12)));
        assert_eq!(claim(" work packages drafted"), None);
        assert_eq!(
            package_claims("M1.18 (2 h) · M0 complete (12 packages): x"),
            vec![("0".to_owned(), 12, 12)]
        );
    }

    #[test]
    fn inserted_milestone_is_its_own() {
        let m1b = "## M1b — usability\n\nBlocked by: —\n\n\
                   | M1b.1 | e | 2 | ✓ #8 |\n| M1b.2 | f | 2 | |\n\n## M2 — UI";
        let detail = DETAIL.replace("## M2 — UI", m1b);
        let summary = SUMMARY.replace("· M2:", "· M1b: 1 of 2 packages · M2:");
        assert_eq!(run(&summary, &detail, &[]), Vec::<String>::new());
        // M1b's rows count for M1b, not M1, and its claim is checked against them.
        let summary = SUMMARY.replace("· M2:", "· M1b: 2 of 2 packages · M2:");
        let errs = run(&summary, &detail, &[]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(
            errs[0].contains("for M1b, docs/roadmap.md has 1 of 2"),
            "{errs:?}"
        );
        // A Blocked by line under M1b is M1b's, not M1's.
        let detail = detail.replace("usability\n\nBlocked by: —", "usability\n\nBlocked by: D49");
        let errs = run(SUMMARY, &detail, &[]);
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
