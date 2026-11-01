//! The Verify tab's findings (architecture §9.1): what one calculation of a setup reported, from
//! the oracle's report and the pipeline's diagnostics, grouped by severity, each with what it
//! points at so it can be located.
//!
//! Nothing here judges a program; it reads what the engine returned. Input it cannot read is
//! kept as a finding with its raw text, never dropped (golden rule 2).

use crate::workspace::location_text;
use pathcraft_engine::Diagnostic;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// How a finding affects the program, in the order the Verify tab lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// An oracle `block` finding or an error: no program is written.
    Block,
    /// An oracle `warn` finding or a pipeline warning: the program is written, the warning stays.
    Warning,
    /// Metrics and notes.
    Info,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Block, Level::Warning, Level::Info];

    pub fn label(self) -> &'static str {
        match self {
            Level::Block => "blocking",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }

    /// The heading of the group in the Verify tab.
    pub fn heading(self) -> &'static str {
        match self {
            Level::Block => "Blocking (no program is written)",
            Level::Warning => "Warnings",
            Level::Info => "Info",
        }
    }
}

/// A place in a posted program: the file's index in the setup's files (the oracle's `file`),
/// 1-based line and byte column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcodeRef {
    pub file: usize,
    pub line: usize,
    pub column: usize,
}

/// One finding of a calculation.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub level: Level,
    pub code: String,
    pub message: String,
    /// From the oracle's report; otherwise a diagnostic of the pipeline (generation, posting).
    pub oracle: bool,
    /// The operation it concerns.
    pub op: Option<String>,
    /// A point in the setup's workpiece frame (its WCS), mm.
    pub point: Option<[f64; 3]>,
    pub gcode: Option<GcodeRef>,
    /// Where it points, as text (a pointer into the job, a file and line, …).
    pub place: Option<String>,
}

impl Finding {
    /// Whether click-to-locate has anything to show.
    pub fn locatable(&self) -> bool {
        self.op.is_some() || self.point.is_some() || self.gcode.is_some()
    }

    /// The finding as one line of text.
    pub fn text(&self) -> String {
        let mut s = format!("{}: {}: {}", self.level.label(), self.code, self.message);
        if let Some(p) = &self.place {
            s.push_str(&format!(" (at {p})"));
        }
        s
    }
}

/// Everything the Verify tab shows of one calculation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VerifyReport {
    /// Grouped by level (blocking first), in report order within a level.
    pub findings: Vec<Finding>,
    /// The oracle's verdict; `None` when the oracle did not run (the pipeline failed before it).
    pub pass: Option<bool>,
    pub coverage_pct: Option<f64>,
    /// Codes with more findings than the report lists (it keeps the worst of each code): the
    /// code and how many there are in all.
    pub unlisted: Vec<(String, u64)>,
    /// Indices into `findings` of acknowledged warnings. Acknowledged warnings stay listed.
    pub acknowledged: BTreeSet<usize>,
}

impl VerifyReport {
    pub fn count(&self, level: Level) -> usize {
        self.findings.iter().filter(|f| f.level == level).count()
    }

    /// Acknowledges warning `index`; anything else is left as it is.
    pub fn acknowledge(&mut self, index: usize) -> bool {
        match self.findings.get(index) {
            Some(f) if f.level == Level::Warning => self.acknowledged.insert(index),
            _ => false,
        }
    }

    /// Warnings not acknowledged yet.
    pub fn open_warnings(&self) -> usize {
        self.findings
            .iter()
            .enumerate()
            .filter(|(i, f)| f.level == Level::Warning && !self.acknowledged.contains(i))
            .count()
    }
}

fn level_of(severity: Severity) -> Level {
    match severity {
        Severity::Error => Level::Block,
        Severity::Warning => Level::Warning,
        Severity::Info => Level::Info,
    }
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

/// Three finite numbers.
fn point(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    let p = [a.first()?, a.get(1)?, a.get(2)?].map(|x| x.as_f64());
    match p {
        [Some(x), Some(y), Some(z)] if a.len() == 3 && [x, y, z].iter().all(|c| c.is_finite()) => {
            Some([x, y, z])
        }
        _ => None,
    }
}

/// The operation a JSON pointer into the job names (`/setups/<i>/operations/<j>…`).
fn op_at(job: &Value, pointer: &str) -> Option<String> {
    let mut parts = pointer.strip_prefix('/')?.split('/');
    let (s, i, o, j) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if s != "setups" || o != "operations" {
        return None;
    }
    let (i, j) = (i.parse::<usize>().ok()?, j.parse::<usize>().ok()?);
    job["setups"]
        .get(i)?
        .get("operations")?
        .get(j)?
        .get("id")?
        .as_str()
        .map(str::to_owned)
}

/// A finding of the oracle's report (oracle.md §2: `code`, `severity`, `file`, `line`,
/// `column`, `at`, `message`, …).
fn oracle_finding(f: &Value) -> Finding {
    let code = f["code"].as_str().unwrap_or("unknown").to_owned();
    // An unknown severity is treated as blocking, never as less than it may be.
    let level = match f["severity"].as_str() {
        Some("warn") => Level::Warning,
        Some("metric") => Level::Info,
        _ => Level::Block,
    };
    let mut message = f["message"].as_str().unwrap_or_default().to_owned();
    if message.is_empty() {
        message = f.to_string();
    }
    let file = index(&f["file"]).unwrap_or(0);
    let gcode = index(&f["line"]).filter(|&l| l > 0).map(|line| GcodeRef {
        file,
        line,
        column: index(&f["column"]).unwrap_or(0),
    });
    let point = point(&f["at"]);
    let place = match (&gcode, &point) {
        (Some(g), Some(p)) => Some(format!(
            "file {} line {}, ({}, {}, {})",
            g.file + 1,
            g.line,
            p[0],
            p[1],
            p[2]
        )),
        (Some(g), None) => Some(format!("file {} line {}", g.file + 1, g.line)),
        (None, Some(p)) => Some(format!("({}, {}, {})", p[0], p[1], p[2])),
        (None, None) => None,
    };
    Finding {
        level,
        code,
        message,
        oracle: true,
        op: None,
        point,
        gcode,
        place,
    }
}

/// A diagnostic of the pipeline; `job` is the job as calculated, for operation pointers.
fn diagnostic_finding(d: &Value, job: &Value) -> Finding {
    let Ok(d) = serde_json::from_value::<Diagnostic>(d.clone()) else {
        // Kept, with its raw text: nothing the engine reports is dropped.
        return Finding {
            level: Level::Warning,
            code: crate::messages::code::UNREADABLE_DIAGNOSTIC.to_owned(),
            message: d.to_string(),
            oracle: false,
            op: None,
            point: None,
            gcode: None,
            place: None,
        };
    };
    let mut f = Finding {
        level: level_of(d.severity),
        code: d.code,
        message: d.message,
        oracle: false,
        op: None,
        point: None,
        gcode: None,
        place: d.location.as_ref().map(location_text),
    };
    match d.location {
        Some(Location::Op { op_id }) => f.op = Some(op_id),
        Some(Location::Job { pointer })
        | Some(Location::File {
            pointer: Some(pointer),
            ..
        }) => f.op = op_at(job, &pointer),
        Some(Location::Point { at }) if at.iter().all(|c| c.is_finite()) => f.point = Some(at),
        Some(Location::GcodeLine { line }) => {
            f.gcode = usize::try_from(line).ok().map(|line| GcodeRef {
                file: 0,
                line,
                column: 0,
            })
        }
        _ => {}
    }
    f
}

/// The findings of one calculation: the oracle's `report` (when the oracle ran), the
/// pipeline's `diagnostics`, and the command's error (`code`, `message`, `location`) when it
/// failed for another reason than the oracle's verdict. The report's findings also come back
/// as diagnostics; each is listed once, from the report, which has its point.
pub fn build(
    job: &Value,
    report: Option<&Value>,
    diagnostics: &[Value],
    error: Option<&Value>,
) -> VerifyReport {
    let mut out = VerifyReport::default();
    let mut from_report = BTreeSet::new();
    if let Some(r) = report.filter(|r| r.is_object()) {
        out.pass = r["pass"].as_bool();
        out.coverage_pct = r["metrics"]["coverage_pct"].as_f64();
        let listed = r["findings"].as_array().map_or(&[][..], Vec::as_slice);
        let mut per_code: BTreeMap<String, u64> = BTreeMap::new();
        for f in listed {
            let f = oracle_finding(f);
            from_report.insert((f.code.clone(), f.message.clone()));
            let n = per_code.entry(f.code.clone()).or_insert(0);
            *n = n.saturating_add(1);
            out.findings.push(f);
        }
        if let Some(counts) = r["counts"].as_object() {
            for (code, n) in counts {
                let total = n.as_u64().unwrap_or(0);
                if total > per_code.get(code).copied().unwrap_or(0) {
                    out.unlisted.push((code.clone(), total));
                }
            }
        }
    }
    if let Some(e) = error {
        out.findings.push(diagnostic_finding(
            &serde_json::json!({
                "severity": "error",
                "code": e["code"],
                "message": e["message"],
                "location": e["location"],
            }),
            job,
        ));
    }
    for d in diagnostics {
        let key = (
            d["code"].as_str().unwrap_or_default().to_owned(),
            d["message"].as_str().unwrap_or_default().to_owned(),
        );
        if from_report.contains(&key) {
            continue;
        }
        out.findings.push(diagnostic_finding(d, job));
    }
    // Blocking first; a stable sort keeps the report's order (worst first) within a level.
    out.findings.sort_by_key(|f| f.level);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job() -> Value {
        json!({ "setups": [{ "id": "top", "operations": [{ "id": "op-1" }, { "id": "op-2" }] }] })
    }

    #[test]
    fn findings_are_grouped_and_located() {
        let report = json!({
            "pass": false,
            "findings": [
                { "code": "unexpected_leftover", "severity": "warn", "file": 0, "line": 0, "column": 0,
                  "at": [1.0, 2.0, -3.0], "message": "leftover" },
                { "code": "fixture_contact", "severity": "block", "file": 1, "line": 22, "column": 1,
                  "at": [104.0, 17.4, -1.0], "message": "clamp" },
            ],
            "counts": { "fixture_contact": 57, "unexpected_leftover": 1 },
            "metrics": { "coverage_pct": 99.5 },
        });
        let diagnostics = [
            // The report's warning again, as job.run returns it: listed once.
            json!({ "severity": "warning", "code": "unexpected_leftover", "message": "leftover" }),
            json!({ "severity": "warning", "code": "unreachable", "message": "too narrow",
                    "location": { "kind": "job", "pointer": "/setups/0/operations/1/geometry" } }),
            json!({ "severity": "info", "code": "disabled", "message": "off",
                    "location": { "kind": "op", "op_id": "op-1" } }),
        ];
        let r = build(&job(), Some(&report), &diagnostics, None);
        let codes: Vec<&str> = r.findings.iter().map(|f| f.code.as_str()).collect();
        assert_eq!(
            codes,
            [
                "fixture_contact",
                "unexpected_leftover",
                "unreachable",
                "disabled"
            ]
        );
        assert_eq!(r.pass, Some(false));
        assert_eq!(r.coverage_pct, Some(99.5));
        assert_eq!(r.unlisted, [("fixture_contact".to_owned(), 57)]);
        let block = &r.findings[0];
        assert_eq!(
            block.gcode,
            Some(GcodeRef {
                file: 1,
                line: 22,
                column: 1
            })
        );
        assert_eq!(block.point, Some([104.0, 17.4, -1.0]));
        assert_eq!(r.findings[2].op.as_deref(), Some("op-2"));
        assert_eq!(r.findings[3].op.as_deref(), Some("op-1"));
        assert_eq!(r.count(Level::Warning), 2);
    }

    #[test]
    fn only_warnings_are_acknowledged_and_they_stay_listed() {
        let diagnostics = [
            json!({ "severity": "error", "code": "e", "message": "m" }),
            json!({ "severity": "warning", "code": "w", "message": "m" }),
        ];
        let mut r = build(&job(), None, &diagnostics, None);
        assert_eq!(r.open_warnings(), 1);
        assert!(!r.acknowledge(0), "a blocking finding is not acknowledged");
        assert!(r.acknowledge(1));
        assert!(!r.acknowledge(7));
        assert_eq!(r.open_warnings(), 0);
        assert_eq!(r.findings.len(), 2);
    }

    /// Malformed input is kept as findings, never dropped and never a panic.
    #[test]
    fn hostile_reports_and_diagnostics_are_kept() {
        let report = json!({
            "pass": "yes",
            "findings": [
                { "severity": "catastrophic", "line": -4, "at": [1.0, "x", 2.0] },
                { "code": "c", "severity": "warn", "line": 1e300, "at": [1.0, 2.0] },
                7,
            ],
            "counts": { "c": "many", "d": 3 },
        });
        let diagnostics = [
            json!("not a diagnostic"),
            json!({ "severity": "warning", "code": "p", "message": "m",
                    "location": { "kind": "point", "at": [1.0, 2.0, 3.0] } }),
            json!({ "severity": "warning", "code": "j", "message": "m",
                    "location": { "kind": "job", "pointer": "/setups/99/operations/x" } }),
        ];
        let error = json!({ "code": "invalid_job", "message": "bad" });
        let r = build(&job(), Some(&report), &diagnostics, Some(&error));
        assert_eq!(r.findings.len(), 7);
        // An unknown severity counts as blocking.
        assert_eq!(r.findings[0].level, Level::Block);
        assert_eq!(r.findings[0].point, None);
        assert!(r.findings.iter().all(|f| f.gcode.is_none()));
        assert!(r.findings.iter().any(|f| f.code == "unreadable_diagnostic"));
        assert!(r.findings.iter().any(|f| f.code == "invalid_job"));
        assert!(r.findings.iter().any(|f| f.point == Some([1.0, 2.0, 3.0])));
        assert_eq!(r.pass, None);
        assert_eq!(r.unlisted, [("d".to_owned(), 3)]);
        // Nothing at all is not a panic either.
        let empty = build(&Value::Null, Some(&Value::Null), &[], None);
        assert!(empty.findings.is_empty());
    }
}
