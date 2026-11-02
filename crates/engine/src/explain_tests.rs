//! The explanations table covers every code (roadmap M2b, exit criterion "every engine error code
//! has an explanation in the Messages table").
//!
//! The codes are read from their definitions in the source of every crate whose problems reach
//! a command's result, so a new code anywhere fails here until it is explained:
//!
//! * every `const NAME: &str = "code";` whose value has the shape of a code (`snake_case`, or the
//!   G-code reader's `E-…`/`W-…`): the `code` modules and the codes defined beside them
//!   (`VERIFICATION_FAILED`, `OFF_PART`, `INTERNAL_PANIC`, …);
//! * every literal code: the first argument of `CommandError::new`, `StrategyError::new`,
//!   `DataError::at` and the oracle's `Finding::new`, the code argument of `Diagnostic::new`,
//!   and `code: "…"` in a struct literal.
//!
//! Test code (`*tests.rs` files and `#[cfg(test)] mod … { }` blocks) is left out; constants
//! that hold no code are listed in [`NOT_CODES`].

use crate::explain::EXPLANATIONS;
use crate::explain::explain;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

/// The source folders of the crates whose codes reach the engine's results, from the
/// repository root: the engine, everything below it that reports problems, and the front ends'
/// last-resort guard (`pathcraft-mcp`, used by the CLI, MCP and the desktop app).
const SOURCES: &[&str] = &[
    "crates/engine/src",
    "crates/geom/src",
    "crates/mesh/src",
    "crates/tool/src",
    "crates/kin/src",
    "crates/job/src",
    "crates/ir/src",
    "crates/import/src",
    "crates/strategy/src",
    "crates/linking/src",
    "crates/post/src",
    "crates/gcode/src",
    "crates/reference/src",
    "oracle/src",
    "crates/mcp/src",
];

/// Constants with a code-shaped value that are no codes: (file, constant).
const NOT_CODES: &[(&str, &str)] = &[
    // The result field that holds a PNG, which MCP turns into image content.
    ("crates/mcp/src/lib.rs", "PNG_FIELD"),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        panic!("cannot read {}", dir.display());
    };
    let mut entries: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "tests" {
                rust_files(&p, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            out.push(p);
        }
    }
}

/// The text without `#[cfg(test)] mod name { … }` blocks (braces counted; the test modules
/// of these crates hold no unbalanced braces in strings).
fn without_test_modules(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("#[cfg(test)]") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "#[cfg(test)]".len()..];
        let item = after.trim_start();
        let is_inline_mod = item.starts_with("mod ")
            && item
                .find(['{', ';'])
                .is_some_and(|i| item.as_bytes()[i] == b'{');
        if !is_inline_mod {
            out.push_str("#[cfg(test)]");
            rest = after;
            continue;
        }
        let open = after.find('{').unwrap();
        let mut depth = 0usize;
        let mut end = after.len();
        for (i, c) in after[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn is_code_shape(s: &str) -> bool {
    let snake = s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    let reader = (s.starts_with("E-") || s.starts_with("W-"))
        && s.len() > 2
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    snake || reader
}

/// A string literal at the start of `s` (after whitespace): its contents.
fn literal(s: &str) -> Option<&str> {
    let s = s.trim_start().strip_prefix('"')?;
    s.find('"').map(|end| &s[..end])
}

/// `const NAME: &str = "value";` (or `&'static str`): every (name, value).
fn string_consts(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices("const ") {
        if at > 0 && text.as_bytes()[at - 1].is_ascii_alphanumeric() {
            continue;
        }
        let rest = &text[at + "const ".len()..];
        let name_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
            .count();
        if name_len == 0 {
            continue;
        }
        let (name, rest) = rest.split_at(name_len);
        let Some(rest) = rest
            .strip_prefix(": &str")
            .or_else(|| rest.strip_prefix(": &'static str"))
        else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        if let Some(value) = literal(rest) {
            out.push((name.to_owned(), value.to_owned()));
        }
    }
    out
}

/// Codes written as literals where a code is expected.
fn literal_codes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for call in [
        "CommandError::new(",
        "StrategyError::new(",
        "DataError::at(",
        "Finding::new(",
    ] {
        for (at, _) in text.match_indices(call) {
            if let Some(c) = literal(&text[at + call.len()..]) {
                out.push(c.to_owned());
            }
        }
    }
    // Diagnostic::new(Severity::X, "code", …)
    for (at, _) in text.match_indices("Diagnostic::new(") {
        let rest = text[at + "Diagnostic::new(".len()..].trim_start();
        let Some(comma) = rest.find(',') else {
            continue;
        };
        if let Some(c) = literal(&rest[comma + 1..]) {
            out.push(c.to_owned());
        }
    }
    // `code: "…"` in a struct literal (not `code::`, not a longer field name).
    for (at, _) in text.match_indices("code:") {
        let before = text[..at].bytes().last();
        if before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let rest = &text[at + "code:".len()..];
        if rest.starts_with(':') {
            continue;
        }
        if let Some(c) = literal(rest) {
            out.push(c.to_owned());
        }
    }
    out
}

/// Every code defined in [`SOURCES`], with where it is defined.
fn defined_codes() -> BTreeMap<String, BTreeSet<String>> {
    let root = root();
    let mut codes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for dir in SOURCES {
        let mut files = Vec::new();
        rust_files(&root.join(dir), &mut files);
        assert!(!files.is_empty(), "{dir}: no sources");
        for f in files {
            let rel = f
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let text = without_test_modules(&std::fs::read_to_string(&f).unwrap());
            for (name, value) in string_consts(&text) {
                if is_code_shape(&value) && !NOT_CODES.contains(&(rel.as_str(), name.as_str())) {
                    codes
                        .entry(value)
                        .or_default()
                        .insert(format!("{rel} {name}"));
                }
            }
            for c in literal_codes(&text) {
                codes
                    .entry(c)
                    .or_default()
                    .insert(format!("{rel} (literal)"));
            }
        }
    }
    codes
}

#[test]
fn every_code_has_an_explanation() {
    let codes = defined_codes();
    // The scan finds the codes of every layer (not an empty or partial set).
    for known in [
        "invalid_job",
        "verification_failed",
        "no_stock_model",
        "unreachable",
        "off_part",
        "feed_limit",
        "invalid_ir",
        "gouge",
        "E-ARC-RADIUS",
        "W-G28",
        "internal_panic",
        "session_reset",
        "no_toolpath",
        "disabled",
        "parse",
    ] {
        assert!(codes.contains_key(known), "the scan missed {known}");
    }
    let missing: Vec<String> = codes
        .iter()
        .filter(|(c, _)| explain(c).is_none())
        .map(|(c, at)| {
            format!(
                "{c} ({})",
                at.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        })
        .collect();
    assert!(
        missing.is_empty(),
        "codes without an explanation in engine::explain::EXPLANATIONS:\n{}",
        missing.join("\n")
    );
    let stale: Vec<&str> = EXPLANATIONS
        .iter()
        .map(|x| x.code)
        .filter(|c| !codes.contains_key(*c))
        .collect();
    assert!(
        stale.is_empty(),
        "explanations of codes that no longer exist: {stale:?}"
    );
    assert_eq!(codes.len(), EXPLANATIONS.len());
}

#[test]
fn explanations_are_unique_and_complete() {
    let mut seen = BTreeSet::new();
    for x in EXPLANATIONS {
        assert!(seen.insert(x.code), "{} is explained twice", x.code);
        assert!(is_code_shape(x.code), "{}", x.code);
        for (what, text) in [
            ("title", x.title),
            ("meaning", x.meaning),
            ("action", x.action),
        ] {
            assert!(!text.trim().is_empty(), "{}: empty {what}", x.code);
            assert_eq!(
                text,
                text.trim(),
                "{}: {what} has spaces at its ends",
                x.code
            );
            assert!(
                !text.contains("  "),
                "{}: {what} has a double space",
                x.code
            );
        }
        assert!(
            !x.title.ends_with('.'),
            "{}: a title is no sentence",
            x.code
        );
        for (what, text) in [("meaning", x.meaning), ("action", x.action)] {
            assert!(
                text.ends_with('.'),
                "{}: the {what} is a sentence ending with a full stop",
                x.code
            );
        }
    }
    assert_eq!(
        explain("gouge").map(|x| x.title),
        Some("Gouge into the part")
    );
    assert_eq!(explain("no_such_code"), None);
}

/// The scanner itself: constants, literals and test modules.
#[test]
fn the_scanner_reads_definitions_and_skips_tests() {
    let text = r#"
pub mod code {
    pub const A_CODE: &str = "a_code";
    pub const READER: &'static str = "E-THING";
    pub const NOT: &str = "not a code";
}
fn f() {
    CommandError::new("lit_one", "m");
    Diagnostic::new(
        Severity::Info,
        "lit_two",
        "m",
        None,
    );
    let x = Finding { code: "lit_three", other: 1 };
    let y = code::A_CODE;
    let z = StrategyError::new(code::A_CODE, "/p", "m");
}
#[cfg(test)]
mod tests {
    fn g() { CommandError::new("in_test", "{}"); }
}
#[cfg(test)]
mod more_tests;
fn h() { DataError::at("after_tests", "/", "m"); }
"#;
    let text = without_test_modules(text);
    let consts = string_consts(&text);
    assert_eq!(
        consts,
        [
            ("A_CODE".to_owned(), "a_code".to_owned()),
            ("READER".to_owned(), "E-THING".to_owned()),
            ("NOT".to_owned(), "not a code".to_owned()),
        ]
    );
    assert!(!is_code_shape("not a code"));
    assert!(!is_code_shape("command.list"));
    assert!(is_code_shape("E-THING"));
    let mut lits = literal_codes(&text);
    lits.sort();
    assert_eq!(lits, ["after_tests", "lit_one", "lit_three", "lit_two"]);
}

/// Plain words for people (M2b.11): numbers rounded to 0.01 for display, paths cut to their
/// file names, a message in the caller's terms told apart from one in plain words, and the
/// cause chosen from them.
#[test]
fn messages_read_in_plain_words() {
    use crate::explain::cause;
    use crate::explain::display_text;
    use crate::explain::is_plain;
    use crate::explain::rounded;
    // Numbers: 0.01, two significant digits below it, no trailing zeros, hostile ones kept.
    assert_eq!(rounded(416.000_000_000_000_06), "416");
    assert_eq!(rounded(9.002_500_000_000_001), "9");
    assert_eq!(rounded(29.801), "29.8");
    assert_eq!(rounded(-4.0), "-4");
    assert_eq!(rounded(0.0025), "0.0025");
    assert_eq!(rounded(-0.000_000_1), "0");
    assert_eq!(rounded(f64::NAN), "NaN");
    assert_eq!(
        display_text(
            "the cutter reaches 9.002500000000001 mm into the part over 416.00000000000006 mm² \
             at (29.801, 29.801, -4)"
        ),
        "The cutter reaches 9 mm into the part over 416 mm² at (29.8, 29.8, -4)."
    );
    // Integers, short decimals, versions and digits in words stay.
    assert_eq!(
        display_text("T1 at 12.5 mm, 300 rpm, pathcraft.job/1, v1.2.3, E-ARC-RADIUS, x1.234"),
        "T1 at 12.5 mm, 300 rpm, pathcraft.job/1, v1.2.3, E-ARC-RADIUS, x1.234."
    );
    assert_eq!(
        display_text("1.2.3456 and 1.23456.7"),
        "1.2.3456 and 1.23456.7."
    );
    // Paths of files become their names; pointers and short paths stay.
    assert_eq!(
        display_text("/tmp/x/files/broken.stl: 24 bytes is too short"),
        "broken.stl: 24 bytes is too short."
    );
    assert_eq!(
        display_text(r"cannot read (C:\parts\plate.dxf) here"),
        "Cannot read (plate.dxf) here."
    );
    assert_eq!(display_text("/w: no"), "/w: no.");
    assert_eq!(display_text(""), "");
    assert_eq!(display_text("done?"), "Done?");
    // The caller's terms.
    for technical in [
        "unknown variant `stp`, expected one of `stl`, `step`",
        "the open job has unsaved edits; save it with job.save, or pass `discard: true`",
        "the edit is rejected: the job would have 1 problem(s); nothing was changed",
        "command.list failed: internal_panic: command.list broke",
        "missing field path at line 1 column 2",
        "max below min at /setups/0/stock/shape",
    ] {
        assert!(!is_plain(technical), "{technical}");
    }
    for plain in [
        "the setup has no operations",
        "/w/part.stl: 24 bytes is too short for binary STL",
        "cannot read /w/job.json: no such file",
        "the unsaved edits of the previously open job were discarded",
        "must be above 0 and at most 1, is 1.5",
    ] {
        assert!(is_plain(plain), "{plain}");
    }
    // The cause: the message when it is plain, else the meaning of its code.
    let x = explain("invalid_job");
    assert_eq!(
        cause(x, "the setup has no operations"),
        "The setup has no operations."
    );
    assert_eq!(
        cause(x, "the edit is rejected: the job would have 2 problem(s)"),
        x.unwrap().meaning
    );
    assert_eq!(cause(x, " "), x.unwrap().meaning);
    assert_eq!(cause(None, "`raw`"), "`raw`.");
}
