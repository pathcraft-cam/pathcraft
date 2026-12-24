//! Controller acceptance sets (M5.26): per v1 dialect, the corpus parts the owner runs on the
//! controller or its official simulator, with the checklist and the results table of
//! [gcode.md §9](../../docs/gcode.md#9-controller-acceptance).
//!
//! `cargo xtask acceptance` posts each part of each set with `pathcraft-cli run` on its
//! machine with the set's controller, verifies the written files again with
//! `pathcraft-cli verify`, compares them byte for byte with the part's golden on that dialect
//! (`tests/golden/<part>/[<dialect>/]`), and writes them with a manifest to
//! `target/acceptance/<dialect>/`. Only verified output leaves it (golden rule 1).
//!
//! The tests check that every dialect of the build has a set of at least three parts, and that
//! each set's goldens cover what the checklist asks: the preamble, arcs where the dialect writes
//! them, the dialect's tool-change procedure, and its line limit.

use pathcraft_post::dialects::Dialect;
use pathcraft_post::dialects::ToolChange;
use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// The corpus parts of one dialect's acceptance set, in the order the owner runs them.
pub struct Set {
    pub dialect: &'static str,
    pub parts: &'static [&'static str],
}

/// The parts, chosen so that together they hold every checklist item: `01-block` (facing, the
/// preamble on its own), `08-pocket-island` (arcs with I and J both non-zero and the longest
/// motion lines of the corpus), `15-plate-two-tools` (three tools: the split-file tool change,
/// a drilled hole, tabs) and `16-linuxcnc-plate` (helix and lead arcs; `G61` on LinuxCNC).
/// All are small enough to cut in an afternoon.
pub const SETS: &[Set] = &[
    Set {
        dialect: "grbl-1.1",
        parts: &[
            "01-block",
            "08-pocket-island",
            "15-plate-two-tools",
            "16-linuxcnc-plate",
        ],
    },
    Set {
        dialect: "linuxcnc",
        parts: &[
            "01-block",
            "08-pocket-island",
            "15-plate-two-tools",
            "16-linuxcnc-plate",
        ],
    },
    // FluidNC runs them on its firmware on the owner's ESP32 without a machine (D88).
    Set {
        dialect: "fluidnc",
        parts: &[
            "01-block",
            "08-pocket-island",
            "15-plate-two-tools",
            "16-linuxcnc-plate",
        ],
    },
];

/// The least number of parts in a set (docs/roadmap.md, M5.26).
pub const MIN_PARTS: usize = 3;

/// What the checklist looks at in one posted file.
#[derive(Debug, PartialEq, Eq)]
pub struct Facts {
    pub lines: usize,
    /// The longest line in characters, and the line itself.
    pub longest: (usize, String),
    /// The longest line that is not only a comment, and the line itself.
    pub longest_code: (usize, String),
    /// Lines with a `G2` or `G3` word.
    pub arcs: usize,
    /// Lines with an `M6` word.
    pub m6: usize,
    /// The words before the first motion line, comments left out.
    pub preamble: Vec<String>,
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    // A comment runs from `(` to `)`, or from `;` to the end of the line; PathCraft writes them
    // on lines of their own.
    let code = line.split(['(', ';']).next().unwrap_or_default();
    code.split_whitespace()
}

fn is_word(w: &str, letter: char, number: u32) -> bool {
    let mut cs = w.chars();
    cs.next().is_some_and(|c| c.eq_ignore_ascii_case(&letter))
        && cs
            .as_str()
            .parse::<u32>()
            .is_ok_and(|n| n == number && !cs.as_str().contains('.'))
}

pub fn facts(text: &str) -> Facts {
    let mut f = Facts {
        lines: 0,
        longest: (0, String::new()),
        longest_code: (0, String::new()),
        arcs: 0,
        m6: 0,
        preamble: Vec::new(),
    };
    let mut moved = false;
    for line in text.lines() {
        f.lines += 1;
        let n = line.chars().count();
        if n > f.longest.0 {
            f.longest = (n, line.to_owned());
        }
        if n > f.longest_code.0 && !line.trim_start().starts_with(['(', ';']) {
            f.longest_code = (n, line.to_owned());
        }
        let ws: Vec<&str> = words(line).collect();
        if ws.iter().any(|w| is_word(w, 'G', 2) || is_word(w, 'G', 3)) {
            f.arcs += 1;
        }
        if ws.iter().any(|w| is_word(w, 'M', 6)) {
            f.m6 += 1;
        }
        if ws.iter().any(|w| (0..=3).any(|g| is_word(w, 'G', g))) {
            moved = true;
        }
        if !moved {
            f.preamble.extend(ws.iter().map(|w| (*w).to_owned()));
        }
    }
    f
}

/// The words a dialect's preamble must set before the first motion (gcode.md §1, "Modes").
pub fn preamble_words(d: &Dialect) -> Vec<&'static str> {
    let s = &d.supports;
    [
        (true, "G17"),
        (true, "G90"),
        (s.g94, "G94"),
        (s.g40, "G40"),
        (s.g80, "G80"),
        (s.g91_1, "G91.1"),
        (s.g49, "G49"),
        (s.g61, "G61"),
    ]
    .into_iter()
    .filter_map(|(on, w)| on.then_some(w))
    .collect()
}

/// Checks one dialect's set: its posted files per part (name and text), as the goldens or a
/// fresh run hold them. Returns every way it falls short of the checklist.
pub fn check_set(d: &Dialect, parts: &[(String, Vec<(String, String)>)]) -> Vec<String> {
    let mut errs = Vec::new();
    if parts.len() < MIN_PARTS {
        errs.push(format!(
            "{}: {} parts, at least {MIN_PARTS} needed",
            d.id,
            parts.len()
        ));
    }
    let (mut arcs, mut longest, mut most_files, mut m6) = (0, 0, 0, 0);
    for (part, files) in parts {
        if files.is_empty() {
            errs.push(format!("{}: {part}: no posted file", d.id));
        }
        most_files = most_files.max(files.len());
        for (name, text) in files {
            let f = facts(text);
            arcs += f.arcs;
            m6 += f.m6;
            longest = longest.max(f.longest.0);
            if f.longest.0 > d.max_line_len {
                errs.push(format!(
                    "{}: {part}/{name}: a line of {} characters, above the dialect's {}",
                    d.id, f.longest.0, d.max_line_len
                ));
            }
            let units = f.preamble.iter().any(|w| w == "G21" || w == "G20");
            let missing: Vec<&str> = preamble_words(d)
                .into_iter()
                .filter(|w| !f.preamble.iter().any(|p| p == w))
                .collect();
            if !units || !missing.is_empty() {
                errs.push(format!(
                    "{}: {part}/{name}: the preamble lacks {}{}",
                    d.id,
                    if units { "" } else { "G20/G21 " },
                    missing.join(" ")
                ));
            }
        }
    }
    if d.arcs && arcs == 0 {
        errs.push(format!(
            "{}: the dialect writes arcs, but no file of its set has one",
            d.id
        ));
    }
    if !d.arcs && arcs > 0 {
        errs.push(format!("{}: arcs in a dialect that writes none", d.id));
    }
    match d.tool_change {
        ToolChange::SplitFiles if most_files < 2 => errs.push(format!(
            "{}: tool changes are split files, but no part of its set has two",
            d.id
        )),
        ToolChange::M6 | ToolChange::M6Probe if m6 == 0 => errs.push(format!(
            "{}: tool changes are M6, but no file of its set has one",
            d.id
        )),
        _ => {}
    }
    if longest == 0 {
        errs.push(format!("{}: the set has no line", d.id));
    }
    errs
}

/// The golden directory of `part` on `dialect`: `tests/golden/<part>/<dialect>/` for a dialect
/// other than its machine's, else `tests/golden/<part>/`.
pub fn golden_dir(root: &Path, part: &str, dialect: &str) -> PathBuf {
    let base = root.join("tests").join("golden").join(part);
    let other = base.join(dialect);
    if other.is_dir() { other } else { base }
}

/// The golden program files of a directory by their suffix after `expected` (`.nc`, `.T1.nc`,
/// `.1.T1.nc`), sorted, with their text.
pub fn golden_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if let Some(suffix) = name.strip_prefix("expected")
            && suffix.ends_with(".nc")
        {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.push((suffix.to_owned(), text));
        }
    }
    out.sort();
    Ok(out)
}

/// One posted file of a set, in running order.
struct Posted {
    part: String,
    file: String,
    tool: String,
    sha256: String,
    facts: Facts,
}

/// `cargo xtask acceptance`: every set posted, verified, compared with its golden and written
/// to `target/acceptance/<dialect>/` with its `README.md` manifest.
pub fn run(
    root: &Path,
    bin: &Path,
    machines_on: &dyn Fn(&str) -> Result<PathBuf, String>,
) -> Result<(), String> {
    let out_root = root.join("target").join("acceptance");
    for set in SETS {
        let dialect = pathcraft_post::dialects::by_id(set.dialect)
            .ok_or_else(|| format!("acceptance: `{}` is not a dialect", set.dialect))?;
        let machines = machines_on(set.dialect)?;
        let dir = out_root.join(set.dialect);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut posted = Vec::new();
        let mut texts = Vec::new();
        for part in set.parts {
            let files = post_part(root, bin, &machines, &dir, part, set.dialect)?;
            texts.push((
                (*part).to_owned(),
                files
                    .iter()
                    .map(|(p, text)| (p.file.clone(), text.clone()))
                    .collect(),
            ));
            posted.extend(files.into_iter().map(|(p, _)| p));
        }
        let errs = check_set(&dialect, &texts);
        if !errs.is_empty() {
            return Err(format!("acceptance: {}", errs.join("\n")));
        }
        let manifest = dir.join("README.md");
        std::fs::write(&manifest, manifest_text(&dialect, &posted))
            .map_err(|e| format!("{}: {e}", manifest.display()))?;
        println!(
            "acceptance: {}: {} files of {} parts, verified and equal to their goldens, in {}",
            set.dialect,
            posted.len(),
            set.parts.len(),
            dir.display()
        );
    }
    Ok(())
}

/// Posts one part on a dialect into `dir`, verifies the files again and compares them with the
/// goldens. Returns the files in running order with their text.
fn post_part(
    root: &Path,
    bin: &Path,
    machines: &Path,
    dir: &Path,
    part: &str,
    dialect: &str,
) -> Result<Vec<(Posted, String)>, String> {
    let job = format!("corpus/{part}/job.json");
    let out = dir.join(format!("{part}.nc"));
    let ran = Command::new(bin)
        .arg("--machines")
        .arg(machines)
        .args(["run", &job, "-o"])
        .arg(&out)
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    let result: Value = serde_json::from_slice(&ran.stdout).map_err(|e| {
        format!(
            "{part} on {dialect}: the CLI printed no JSON ({e}): {}",
            String::from_utf8_lossy(&ran.stderr)
        )
    })?;
    let value = &result["value"];
    let errors = result["diagnostics"]
        .as_array()
        .map_or(0, |d| d.iter().filter(|d| d["severity"] == "error").count());
    if !ran.status.success()
        || result["ok"] != Value::Bool(true)
        || value["report"]["pass"] != Value::Bool(true)
        || errors > 0
    {
        return Err(format!(
            "{part} on {dialect}: not a passing program: {}",
            result["error"]["message"]
                .as_str()
                .unwrap_or("the oracle report does not pass")
        ));
    }
    if value["dialect"] != dialect {
        return Err(format!(
            "{part}: posted for {} instead of {dialect}",
            value["dialect"]
        ));
    }
    let files = value["files"]
        .as_array()
        .ok_or_else(|| format!("{part} on {dialect}: no `files` in the result"))?;
    let golden = golden_files(&golden_dir(root, part, dialect))?;
    let mut posted = Vec::new();
    for f in files {
        let name = f["name"].as_str().unwrap_or_default();
        let suffix = if files.len() == 1 {
            ".nc".to_owned()
        } else {
            format!(".{name}.nc")
        };
        let path = dir.join(format!("{part}{suffix}"));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("{part} on {dialect}: {}: {e}", path.display()))?;
        match golden.iter().find(|(s, _)| *s == suffix) {
            Some((_, g)) if *g == text => {}
            Some(_) => {
                return Err(format!(
                    "{part} on {dialect}: {} differs from its golden; run `cargo xtask golden`",
                    path.display()
                ));
            }
            None => {
                return Err(format!(
                    "{part} on {dialect}: no golden expected{suffix} beside {}",
                    path.display()
                ));
            }
        }
        posted.push((
            Posted {
                part: part.to_owned(),
                file: format!("{part}{suffix}"),
                tool: f["tool"]
                    .as_u64()
                    .map_or(String::new(), |t| format!("T{t}")),
                sha256: f["sha256"].as_str().unwrap_or_default().to_owned(),
                facts: facts(&text),
            },
            text,
        ));
    }
    if posted.len() != golden.len() {
        return Err(format!(
            "{part} on {dialect}: {} files posted, {} goldens",
            posted.len(),
            golden.len()
        ));
    }
    // The written files on their own, as the owner will have them.
    let verify = Command::new(bin)
        .arg("--machines")
        .arg(machines)
        .arg("verify")
        .args(posted.iter().map(|(p, _)| dir.join(&p.file)))
        .args(["--job", &job])
        .args(
            posted
                .iter()
                .flat_map(|(p, _)| ["--tool", p.tool.trim_start_matches('T')]),
        )
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    if !verify.status.success() {
        return Err(format!(
            "{part} on {dialect}: `pathcraft-cli verify` does not pass the written files: {}",
            String::from_utf8_lossy(&verify.stdout)
        ));
    }
    Ok(posted)
}

fn manifest_text(d: &Dialect, posted: &[Posted]) -> String {
    let mut s = format!(
        "# Controller acceptance: {}\n\n\
         The files of this set, posted, verified by the oracle and equal to their goldens. Run\n\
         them in this order with the checklist of docs/gcode.md §9 and record the results\n\
         there. Each part's stock, work offset and tools are in corpus/<part>/README.md.\n\n\
         | # | File | Part | Tool | Lines | Longest line | G2/G3 lines | SHA-256 |\n\
         |---|---|---|---|---|---|---|---|\n",
        d.id
    );
    let mut longest = (0, String::new(), String::new());
    let mut code = (0, String::new(), String::new());
    for (i, p) in posted.iter().enumerate() {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | `{}` |\n",
            i + 1,
            p.file,
            p.part,
            p.tool,
            p.facts.lines,
            p.facts.longest.0,
            p.facts.arcs,
            p.sha256
        ));
        if p.facts.longest.0 > longest.0 {
            longest = (p.facts.longest.0, p.facts.longest.1.clone(), p.file.clone());
        }
        if p.facts.longest_code.0 > code.0 {
            code = (
                p.facts.longest_code.0,
                p.facts.longest_code.1.clone(),
                p.file.clone(),
            );
        }
    }
    s.push_str(&format!(
        "\nThe longest line of the set ({} characters, {}):\n\n    {}\n\n\
         Its longest line that is not only a comment ({} characters, {}):\n\n    {}\n\n\
         The dialect writes lines of at most {} characters.\n",
        longest.0, longest.2, longest.1, code.0, code.2, code.1, d.max_line_len
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    /// Every dialect of the build that is to be accepted has a set, and every set such a
    /// dialect: a new dialect fails here until its set is chosen. A dialect with no acceptance
    /// run (stock Smoothieware, D100) has no set.
    #[test]
    fn every_dialect_has_exactly_one_set() {
        let mut built: Vec<&str> = pathcraft_post::dialects::all()
            .iter()
            .filter(|d| d.not_accepted.is_none())
            .map(|d| d.id)
            .collect();
        built.sort_unstable();
        let mut sets: Vec<&str> = SETS.iter().map(|s| s.dialect).collect();
        sets.sort_unstable();
        assert_eq!(sets, built);
    }

    /// Each set, read from the goldens it will post, holds every checklist item.
    #[test]
    fn every_set_covers_the_checklist_in_its_goldens() {
        let root = root();
        for set in SETS {
            let d = pathcraft_post::dialects::by_id(set.dialect);
            assert!(d.is_some(), "{}", set.dialect);
            let Some(d) = d else { continue };
            let parts: Vec<(String, Vec<(String, String)>)> = set
                .parts
                .iter()
                .map(|p| {
                    let files = golden_files(&golden_dir(&root, p, set.dialect));
                    assert!(files.is_ok(), "{p}: {files:?}");
                    ((*p).to_owned(), files.unwrap_or_default())
                })
                .collect();
            let errs = check_set(&d, &parts);
            assert!(errs.is_empty(), "{}", errs.join("\n"));
        }
    }

    /// The results tables of gcode.md §9 name each set's parts, one row per part, in order.
    #[test]
    fn gcode_md_has_a_results_table_per_set() {
        let doc = std::fs::read_to_string(root().join("docs").join("gcode.md"));
        assert!(doc.is_ok());
        let doc = doc.unwrap_or_default();
        let sec = doc
            .split("## 9. Controller acceptance")
            .nth(1)
            .unwrap_or_default();
        assert!(!sec.is_empty(), "gcode.md has no §9");
        for set in SETS {
            let head = format!("### Results: `{}`", set.dialect);
            let table = sec.split(&head).nth(1).unwrap_or_default();
            assert!(!table.is_empty(), "no `{head}` in gcode.md §9");
            let rows: Vec<&str> = table
                .lines()
                .skip_while(|l| !l.starts_with('|'))
                .take_while(|l| l.starts_with('|'))
                .skip(2)
                .filter_map(|l| l.split('|').nth(1).map(str::trim))
                .collect();
            let want: Vec<String> = set.parts.iter().map(|p| format!("`{p}`")).collect();
            assert_eq!(rows, want, "{head}");
        }
    }

    #[test]
    fn facts_count_arcs_tool_changes_and_the_preamble() {
        let text = "(PathCraft job: x)\nG21\nG17 G90 G91.1 G94\nG40 G80 G49\nG54\n\
                    G0 Z5\nG2 X1 Y0 I0.5 J0 F100\nG3 X0 Y0 I-0.5 J0\nT2 M6\nG20.1\nM30\n";
        let f = facts(text);
        assert_eq!(f.lines, 11);
        assert_eq!(f.arcs, 2);
        assert_eq!(f.m6, 1);
        assert_eq!(f.longest, (21, "G2 X1 Y0 I0.5 J0 F100".to_owned()));
        assert_eq!(f.longest_code, f.longest);
        let g = facts("(a long comment line)\nG0 Z5\n");
        assert_eq!(g.longest.0, 21);
        assert_eq!(g.longest_code, (5, "G0 Z5".to_owned()));
        assert_eq!(
            f.preamble,
            [
                "G21", "G17", "G90", "G91.1", "G94", "G40", "G80", "G49", "G54"
            ]
        );
        // G20.1, G02 and M06 are not G20 or other words by accident; G02 is an arc.
        assert!(!is_word("G20.1", 'G', 20));
        assert!(is_word("G02", 'G', 2));
        assert!(is_word("M06", 'M', 6));
        assert!(!is_word("G21", 'G', 2));
    }

    /// A set that misses each item is told so: too few parts, no arcs, no second file, a line
    /// over the limit, a preamble without its words.
    #[test]
    fn check_set_names_every_gap() {
        let d = pathcraft_post::dialects::by_id("linuxcnc");
        assert!(d.is_some());
        let Some(d) = d else { return };
        let long = format!("G1 X1 F100 ({})", "x".repeat(80));
        let parts = vec![(
            "a".to_owned(),
            vec![(
                ".nc".to_owned(),
                format!("G21\nG17 G90 G94\nG0 Z5\n{long}\n"),
            )],
        )];
        let errs = check_set(&d, &parts).join("\n");
        for want in [
            "1 parts, at least 3",
            "no file of its set has one",
            "no part of its set has two",
            "above the dialect's 70",
            "the preamble lacks G40 G80 G91.1 G49 G61",
        ] {
            assert!(errs.contains(want), "`{want}` not in:\n{errs}");
        }
    }
}
