//! `cargo xtask roadmap`: package progress derived from git, not typed into the docs
//! (AGENTS.md, golden rule 6).
//!
//! - The plan is the package tables of `docs/roadmap.md`: under each `## Mn — title (≈ N h)`
//!   heading, rows `| Mn.k | description | hours | done |`.
//! - A package is done when its Done cell holds a ✓, or when a pull request for it is merged on
//!   the current branch's first-parent history: a merge `Merge pull request #N from
//!   <owner>/<ID>-<slug>` (the ID taken from the pull request's title, the merge's body, else
//!   from the branch), or a squash `<ID>: … (#N)`. A pull request titled as a shared change
//!   (AGENTS.md, "Picking work") lands before its package and does not count.
//! - Per milestone it prints the packages done of all, the open IDs and the open hours: the
//!   open packages' estimates, or the heading's estimate for a milestone without a table. The
//!   totals are the hours left to v1.0 (M1–M5) and to the 4th axis (M6–M7).

use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// One work package row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub id: String,
    pub hours: u32,
    /// A ✓ in the Done column.
    pub ticked: bool,
}

/// One `## Mn` section of `docs/roadmap.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Milestone {
    /// Without the `M`: `2`, `2b`.
    pub key: String,
    /// The heading's `(≈ N h)`.
    pub estimate: Option<u32>,
    pub packages: Vec<Package>,
}

impl Milestone {
    /// The milestone's number without its letter (`2b` → 2).
    pub fn number(&self) -> Option<u32> {
        let digits: String = self.key.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }

    /// The packages not done: no ✓ and no merged pull request.
    pub fn open<'a>(&'a self, merged: &'a BTreeMap<String, Vec<u32>>) -> Vec<&'a Package> {
        self.packages
            .iter()
            .filter(|p| !p.ticked && !merged.contains_key(&p.id))
            .collect()
    }

    /// Hours left: the open packages' estimates, or the heading's estimate without a table.
    pub fn open_hours(&self, merged: &BTreeMap<String, Vec<u32>>) -> Result<u32, String> {
        if self.packages.is_empty() {
            return self
                .estimate
                .ok_or_else(|| format!("M{} has no package table and no `(≈ N h)`", self.key));
        }
        self.open(merged)
            .iter()
            .try_fold(0u32, |sum, p| sum.checked_add(p.hours))
            .ok_or_else(|| format!("M{}: the open hours overflow", self.key))
    }
}

/// The cells of a Markdown table row, trimmed.
pub fn cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

/// A milestone key without the `M`: digits, then at most one lowercase letter for a milestone
/// inserted between two others (`2b`, after `2`). Returns the key and the rest of `s`.
pub fn milestone_key(s: &str) -> Option<(String, &str)> {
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
pub fn milestone(s: &str) -> Option<String> {
    let (key, rest) = milestone_key(s.strip_prefix('M')?)?;
    if rest.starts_with('.') {
        return None;
    }
    Some(key)
}

/// A package ID at the start of `s` (`M2b.10` in `M2b.10-slug`): (milestone key, ID, rest).
pub fn package_id(s: &str) -> Option<(String, String, &str)> {
    let (key, rest) = milestone_key(s.strip_prefix('M')?)?;
    let rest = rest.strip_prefix('.')?;
    let k = rest.chars().take_while(char::is_ascii_digit).count();
    if k == 0 {
        return None;
    }
    let tail = rest.get(k..)?;
    if tail
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let id = format!("M{key}.{}", rest.get(..k)?);
    Some((key, id, tail))
}

/// The `N` of a heading's `(≈ N h` .
fn heading_estimate(heading: &str) -> Option<u32> {
    let after = heading.split_once("(≈")?.1.trim_start();
    let n: String = after.chars().take_while(char::is_ascii_digit).collect();
    after
        .get(n.len()..)?
        .trim_start()
        .starts_with('h')
        .then_some(())?;
    n.parse().ok()
}

/// The milestones and their packages, in the order of `docs/roadmap.md`.
pub fn parse(detail: &str) -> Result<Vec<Milestone>, String> {
    let mut out: Vec<Milestone> = Vec::new();
    let mut seen = BTreeSet::new();
    for (n, line) in detail.lines().enumerate() {
        let at = || format!("docs/roadmap.md:{}", n + 1);
        if let Some(h) = line.strip_prefix("## ") {
            if let Some(key) = milestone(h) {
                if out.iter().any(|m| m.key == key) {
                    return Err(format!("{}: a second `## M{key}` heading", at()));
                }
                out.push(Milestone {
                    key,
                    estimate: heading_estimate(h),
                    packages: Vec::new(),
                });
            }
            continue;
        }
        if !line.starts_with("| M") {
            continue;
        }
        let c = cells(line);
        let Some((key, id, "")) = c.first().and_then(|s| package_id(s)) else {
            continue;
        };
        let Some(current) = out.last_mut() else {
            return Err(format!("{}: {id} comes before any `## M` heading", at()));
        };
        if current.key != key {
            return Err(format!(
                "{}: {id} is in the table of M{}, not of M{key}",
                at(),
                current.key
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("{}: {id} has a second row", at()));
        }
        if c.len() < 4 {
            return Err(format!(
                "{}: {id}: expected `| ID | work package | h | done |`",
                at()
            ));
        }
        let h = c.get(2).copied().unwrap_or_default();
        let hours = h.parse().map_err(|_| {
            format!(
                "{}: {id}: the estimate `{h}` is not a whole number of hours",
                at()
            )
        })?;
        let ticked = c.last().is_some_and(|d| d.starts_with('✓'));
        current.packages.push(Package { id, hours, ticked });
    }
    if out.is_empty() {
        return Err("docs/roadmap.md: no `## Mn` milestone headings".to_owned());
    }
    Ok(out)
}

/// Package ID → the pull requests merged for it, from `git log --first-parent
/// --format=%s%x1f%b%x1e` (subject and body of each commit, separated by U+001F, each commit
/// ended by U+001E).
pub fn merged(log: &str) -> BTreeMap<String, Vec<u32>> {
    let mut out: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for record in log.split('\u{1e}') {
        let (subject, body) = record.split_once('\u{1f}').unwrap_or((record, ""));
        let subject = subject.trim();
        if let Some((pr, id)) = merge_commit(subject, body).or_else(|| squash_commit(subject)) {
            out.entry(id).or_default().push(pr);
        }
    }
    for prs in out.values_mut() {
        prs.sort_unstable();
        prs.dedup();
    }
    out
}

fn shared_change(title: &str) -> bool {
    title.to_lowercase().contains("shared change")
}

/// `Merge pull request #N from owner/branch` with the pull request's title as the body.
fn merge_commit(subject: &str, body: &str) -> Option<(u32, String)> {
    let rest = subject.strip_prefix("Merge pull request #")?;
    let (n, rest) = rest.split_once(' ')?;
    let pr = n.parse().ok()?;
    let branch = rest.strip_prefix("from ")?.split_once('/')?.1;
    let title = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if shared_change(title) {
        return None;
    }
    let from_title = package_id(title)
        .filter(|(_, _, tail)| tail.starts_with(':'))
        .map(|(_, id, _)| id);
    let from_branch = || {
        package_id(branch)
            .filter(|(_, _, tail)| tail.is_empty() || tail.starts_with('-'))
            .map(|(_, id, _)| id)
    };
    Some((pr, from_title.or_else(from_branch)?))
}

/// `<ID>: … (#N)`, a squash merge.
fn squash_commit(subject: &str) -> Option<(u32, String)> {
    let (_, id, tail) = package_id(subject)?;
    if !tail.starts_with(':') || shared_change(tail) {
        return None;
    }
    let n = subject.strip_suffix(')')?.rsplit_once("(#")?.1;
    Some((n.parse().ok()?, id))
}

/// The report `cargo xtask roadmap` prints.
pub fn report(
    milestones: &[Milestone],
    merged: &BTreeMap<String, Vec<u32>>,
) -> Result<String, String> {
    let mut lines = Vec::new();
    let (mut v1, mut fourth) = (0u32, 0u32);
    for m in milestones {
        let hours = m.open_hours(merged)?;
        let open = m.open(merged);
        let name = format!("M{}", m.key);
        let line = if m.packages.is_empty() {
            format!("{name:<4} no package table yet; {hours} h estimated")
        } else {
            let done = m.packages.len() - open.len();
            let ids: Vec<&str> = open.iter().map(|p| p.id.as_str()).collect();
            let open_text = if ids.is_empty() {
                "every package done".to_owned()
            } else {
                format!("open {}: {hours} h", ids.join(", "))
            };
            format!(
                "{name:<4} {done:>2} of {:>2} packages done; {open_text}",
                m.packages.len()
            )
        };
        lines.push(line);
        let total = match m.number() {
            Some(1..=5) => &mut v1,
            Some(6..=7) => &mut fourth,
            _ => continue,
        };
        *total = total
            .checked_add(hours)
            .ok_or_else(|| "the remaining hours overflow".to_owned())?;
    }
    let known: BTreeSet<&str> = milestones
        .iter()
        .flat_map(|m| m.packages.iter().map(|p| p.id.as_str()))
        .collect();
    let stray: Vec<String> = merged
        .iter()
        .filter(|(id, _)| !known.contains(id.as_str()))
        .map(|(id, prs)| {
            let prs: Vec<String> = prs.iter().map(|n| format!("#{n}")).collect();
            format!("{id} ({})", prs.join(", "))
        })
        .collect();
    lines.push(String::new());
    lines.push(format!(
        "Remaining to v1.0 (M1–M5, 3-axis): ~{v1} agent-hours"
    ));
    lines.push(format!(
        "Remaining to the 4th axis (M6–M7): ~{fourth} agent-hours"
    ));
    if !stray.is_empty() {
        lines.push(format!(
            "Merged pull requests for IDs without a row in docs/roadmap.md: {}",
            stray.join(", ")
        ));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAIL: &str = "\
# PathCraft roadmap

## M0 — Skeleton (≈ 10 h)

| ID | Work package | h | Done |
|---|---|---|---|
| M0.1 | a | 4 | ✓ #5 |
| M0.2 | b | 6 | ✓ #5 (1.0 h) |

## M2b — Usability (≈ 20 h)

| M2b.1 | c | 8 | |
| M2b.2 | d | 5 | |
| M2b.3 | e | 7 | |

## M4 — Adaptive (≈ 150 h)

Exit criteria:

## M6 — Indexed 4th axis, 3+1 (≈ 130 h, ±100 %)
";

    fn log(commits: &[(&str, &str)]) -> String {
        commits
            .iter()
            .map(|(s, b)| format!("{s}\u{1f}{b}\n\u{1e}\n"))
            .collect()
    }

    #[test]
    fn tables_parse() {
        let ms = parse(DETAIL).unwrap_or_default();
        let keys: Vec<&str> = ms.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["0", "2b", "4", "6"]);
        assert_eq!(ms[0].estimate, Some(10));
        assert_eq!(ms[3].estimate, Some(130));
        assert_eq!(ms[1].packages.len(), 3);
        assert_eq!(
            ms[0].packages[1],
            Package {
                id: "M0.2".to_owned(),
                hours: 6,
                ticked: true
            }
        );
        assert!(ms[2].packages.is_empty());
    }

    #[test]
    fn bad_tables_are_errors() {
        let bad_hours = DETAIL.replace("| M2b.2 | d | 5 |", "| M2b.2 | d | five |");
        let e = parse(&bad_hours).err().unwrap_or_default();
        assert!(e.contains(":13: M2b.2: the estimate `five`"), "{e}");
        let wrong_table = DETAIL.replace("| M2b.3 |", "| M0.3 |");
        let e = parse(&wrong_table).err().unwrap_or_default();
        assert!(e.contains("M0.3 is in the table of M2b"), "{e}");
        let twice = DETAIL.replace("| M2b.3 |", "| M2b.2 |");
        let e = parse(&twice).err().unwrap_or_default();
        assert!(e.contains("M2b.2 has a second row"), "{e}");
        let short = DETAIL.replace("| M2b.3 | e | 7 | |", "| M2b.3 | e |");
        let e = parse(&short).err().unwrap_or_default();
        assert!(e.contains("expected `| ID"), "{e}");
        assert!(parse("# nothing\n").is_err());
    }

    #[test]
    fn merges_and_squashes_name_their_package() {
        let log = log(&[
            (
                "Merge pull request #144 from p3rd1x/M2b.1-preview",
                "M2b.1: preview readability",
            ),
            // The branch names no package; the title does.
            (
                "Merge pull request #59 from p3rd1x/claude/nifty",
                "M2b.2: the ribbon",
            ),
            // A shared change lands before its package.
            (
                "Merge pull request #116 from p3rd1x/M2b.3-scene-shared",
                "M2b.3: view.scene returns parts (shared change)",
            ),
            ("M0.1: facing (#7)", ""),
            ("chore: docs (#8)", ""),
            ("D49: who writes the oracle", ""),
            (
                "Merge pull request #9 from p3rd1x/chore-deps",
                "chore: deps",
            ),
            ("Merge pull request #10 from p3rd1x/M9.9-stray", ""),
        ]);
        let m = merged(&log);
        let ids: Vec<(&str, &[u32])> = m.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
        assert_eq!(
            ids,
            [
                ("M0.1", &[7][..]),
                ("M2b.1", &[144][..]),
                ("M2b.2", &[59][..]),
                ("M9.9", &[10][..])
            ]
        );
    }

    #[test]
    fn report_counts_and_totals() {
        let ms = parse(DETAIL).unwrap_or_default();
        let m = merged(&log(&[(
            "Merge pull request #12 from o/M2b.2-x",
            "M2b.2: d",
        )]));
        let r = report(&ms, &m).unwrap_or_default();
        assert!(
            r.contains("M0    2 of  2 packages done; every package done"),
            "{r}"
        );
        assert!(
            r.contains("M2b   1 of  3 packages done; open M2b.1, M2b.3: 15 h"),
            "{r}"
        );
        assert!(
            r.contains("M4   no package table yet; 150 h estimated"),
            "{r}"
        );
        // M2b's open packages plus M4's estimate; M0 is not counted.
        assert!(r.contains("v1.0 (M1–M5, 3-axis): ~165 agent-hours"), "{r}");
        assert!(r.contains("(M6–M7): ~130 agent-hours"), "{r}");
        assert!(!r.contains("without a row"), "{r}");
    }

    #[test]
    fn a_milestone_without_table_or_estimate_is_an_error() {
        let detail = DETAIL.replace("## M4 — Adaptive (≈ 150 h)", "## M4 — Adaptive");
        let ms = parse(&detail).unwrap_or_default();
        let e = report(&ms, &BTreeMap::new()).err().unwrap_or_default();
        assert!(e.contains("M4 has no package table"), "{e}");
    }

    #[test]
    fn ids_and_estimates() {
        assert_eq!(
            package_id("M2b.10-scene"),
            Some(("2b".to_owned(), "M2b.10".to_owned(), "-scene"))
        );
        assert_eq!(package_id("M2b"), None);
        assert_eq!(package_id("M2.x"), None);
        assert_eq!(package_id("M2.1x"), None);
        assert_eq!(heading_estimate("M6 — x (≈ 130 h, ±100 %)"), Some(130));
        assert_eq!(heading_estimate("M2 — UI"), None);
        assert_eq!(heading_estimate("M2 (≈ many h)"), None);
    }
}
