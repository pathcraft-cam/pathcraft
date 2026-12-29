use super::*;
use crate::theme;
use serde_json::json;

fn job() -> Value {
    json!({ "setups": [{ "id": "top", "operations": [
        { "id": "op-1", "kind": { "pocket": {} }, "tool": "flat6" },
        { "id": "op-2", "kind": { "profile": {} }, "tool": "flat6" },
    ] }] })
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
    let ops = json!([{ "op": "op-2", "file": 1, "first": 10, "last": 30 }]);
    let diagnostics = [
        // The report's warning again, as job.run returns it: listed once.
        json!({ "severity": "warning", "code": "unexpected_leftover", "message": "leftover" }),
        json!({ "severity": "warning", "code": "unreachable", "message": "too narrow",
                "location": { "kind": "job", "pointer": "/setups/0/operations/1/geometry",
                              "at": [5.0, 6.0, -2.0] } }),
        json!({ "severity": "info", "code": "disabled", "message": "off",
                "location": { "kind": "op", "op_id": "op-1" } }),
    ];
    let r = build(&job(), Some(&report), Some(&ops), &diagnostics, None);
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
    assert_eq!(
        r.unlisted,
        [Unlisted {
            code: "fixture_contact".to_owned(),
            level: Level::Block,
            total: 57,
            listed: 1
        }]
    );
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
    // Its line is in op-2's lines.
    assert_eq!(block.op.as_deref(), Some("op-2"));
    assert_eq!(r.findings[1].op, None, "a leftover is the whole program's");
    assert_eq!(r.findings[2].op.as_deref(), Some("op-2"));
    // A strategy's diagnostic with a place is located at it (M2l.12).
    assert_eq!(r.findings[2].point, Some([5.0, 6.0, -2.0]));
    assert_eq!(r.findings[3].op.as_deref(), Some("op-1"));
    assert_eq!(r.count(Level::Warning), 2);
    assert_eq!(r.total(Level::Block), 57);
    assert_eq!(r.op_label("op-1"), "op-1 · pocket · flat6");
}

#[test]
fn only_warnings_are_acknowledged_and_they_stay_listed() {
    let diagnostics = [
        json!({ "severity": "error", "code": "e", "message": "m" }),
        json!({ "severity": "warning", "code": "w", "message": "m" }),
    ];
    let mut r = build(&job(), None, None, &diagnostics, None);
    assert_eq!(r.open_warnings(), 1);
    assert!(!r.acknowledge(0), "a blocking finding is not acknowledged");
    assert!(r.acknowledge(1));
    assert!(!r.acknowledge(7));
    assert_eq!(r.open_warnings(), 0);
    assert_eq!(r.findings.len(), 2);
    // Still in its group, and still counted.
    let groups = r.groups();
    assert!(groups.iter().any(|g| g.listed == [1]));
    assert_eq!(r.total(Level::Warning), 1);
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
    let ops = json!([7, { "op": 3 }, { "op": "x", "file": -1, "first": 1, "last": 2 }]);
    let diagnostics = [
        json!("not a diagnostic"),
        json!({ "severity": "warning", "code": "p", "message": "m",
                "location": { "kind": "point", "at": [1.0, 2.0, 3.0] } }),
        json!({ "severity": "warning", "code": "j", "message": "m",
                "location": { "kind": "job", "pointer": "/setups/99/operations/x" } }),
    ];
    let error = json!({ "code": "invalid_job", "message": "bad" });
    let r = build(
        &job(),
        Some(&report),
        Some(&ops),
        &diagnostics,
        Some(&error),
    );
    assert_eq!(r.findings.len(), 7);
    // An unknown severity counts as blocking.
    assert_eq!(r.findings[0].level, Level::Block);
    assert_eq!(r.findings[0].point, None);
    assert!(r.findings.iter().all(|f| f.gcode.is_none()));
    assert!(r.findings.iter().any(|f| f.code == "unreadable_diagnostic"));
    assert!(r.findings.iter().any(|f| f.code == "invalid_job"));
    assert!(r.findings.iter().any(|f| f.point == Some([1.0, 2.0, 3.0])));
    assert_eq!(r.pass, None);
    // A kind none of whose findings is listed counts as blocking.
    assert_eq!(
        r.unlisted,
        [Unlisted {
            code: "d".to_owned(),
            level: Level::Block,
            total: 3,
            listed: 0
        }]
    );
    let groups = r.groups();
    let in_groups: u64 = groups.iter().map(Group::count).sum();
    assert_eq!(in_groups, 7 + 3);
    // Findings only counted are "not listed".
    let d = groups.iter().find(|g| g.code == "d").unwrap();
    assert_eq!(r.group_heading(d), "d · not listed (3)");
    for f in &r.findings {
        assert!(!f.display().is_empty());
    }
    // Nothing at all is not a panic either.
    let empty = build(
        &Value::Null,
        Some(&Value::Null),
        Some(&Value::Null),
        &[],
        None,
    );
    assert!(empty.findings.is_empty());
    assert!(empty.groups().is_empty());
    assert_eq!(Verdict::of(Ok(()), &empty), Verdict::Passed);
}

/// D57: the verdict in words and colour. A clean pass only without warnings; a pass with
/// warnings, a leftover among them, in the warning colour, also when every warning is
/// acknowledged; a failure with the report's count of blocking findings, listed or not.
#[test]
fn the_verdict_says_passed_with_warnings_and_failed_with_its_count() {
    let clean =
        json!({ "pass": true, "findings": [], "counts": {}, "metrics": { "coverage_pct": 100.0 } });
    let r = build(&job(), Some(&clean), None, &[], None);
    let v = Verdict::of(Ok(()), &r);
    assert_eq!(v, Verdict::Passed);
    assert_eq!(v.words(), "passed");
    assert_eq!(v.severity(), theme::Severity::Ok);
    assert!(v.passed());

    // A leftover is a warning: never a clean pass, whatever its size.
    let leftover = json!({
        "pass": true,
        "findings": [
            { "code": "unexpected_leftover", "severity": "warn", "file": 0, "line": 0, "column": 0,
              "at": [62.025000000000006, 2.5, -14.23757266998291],
              "message": "unexpected leftover: 416.00000000000006 mm², up to 9.76242733001709 mm above the target" },
        ],
        "counts": { "unexpected_leftover": 66 },
    });
    let diagnostics = [
        json!({ "severity": "warning", "code": "unreachable", "message": "too narrow",
                "location": { "kind": "job", "pointer": "/setups/0/operations/0/geometry" } }),
    ];
    let mut r = build(&job(), Some(&leftover), None, &diagnostics, None);
    let v = Verdict::of(Ok(()), &r);
    // 66 leftovers (one listed) and the pipeline's warning.
    assert_eq!(v, Verdict::PassedWithWarnings(67));
    assert_eq!(v.words(), "passed with 67 warnings");
    assert_eq!(v.severity(), theme::Severity::Warning);
    assert_eq!(v.severity().color(), theme::color::WARNING);
    assert!(v.passed());
    for i in 0..r.findings.len() {
        r.acknowledge(i);
    }
    assert_eq!(r.open_warnings(), 0);
    assert_eq!(
        Verdict::of(Ok(()), &r),
        Verdict::PassedWithWarnings(67),
        "acknowledged warnings still stand"
    );
    let one = build(
        &job(),
        Some(&json!({ "pass": true, "findings": [leftover["findings"][0].clone()], "counts": {} })),
        None,
        &[],
        None,
    );
    assert_eq!(Verdict::of(Ok(()), &one).words(), "passed with 1 warning");

    // Failed: the count is the report's, not the 20 it lists.
    let block = |i: u32| {
        json!({ "code": "gouge", "severity": "block", "file": 0, "line": 100 + i, "column": 1,
                "at": [29.801, 29.801, -4.0],
                "message": "the cutter reaches 9.002500000000001 mm into the part (tip inside the solid)" })
    };
    let failed = json!({
        "pass": false,
        "findings": (0..20).map(block).collect::<Vec<_>>(),
        "counts": { "gouge": 202 },
    });
    let r = build(&job(), Some(&failed), None, &[], None);
    let v = Verdict::of(Err("verification_failed"), &r);
    assert_eq!(v, Verdict::Failed(202));
    assert_eq!(v.words(), "failed with 202 blocking findings");
    assert_eq!(v.severity(), theme::Severity::Error);
    assert!(!v.passed());
    assert_eq!(
        Verdict::of(Err("invalid_job"), &r).words(),
        "not verified (invalid_job)"
    );
    assert_eq!(Verdict::Failed(1).words(), "failed with 1 blocking finding");
}

/// Lengths, areas and points at 0.01 for display; the message as reported stays in the
/// finding's text (the tooltip).
#[test]
fn numbers_are_shown_at_a_hundredth() {
    let report = json!({
        "pass": false,
        "findings": [
            { "code": "unexpected_leftover", "severity": "warn", "file": 0, "line": 0, "column": 0,
              "at": [62.025000000000006, 2.5, -14.23757266998291],
              "message": "unexpected leftover: 416.00000000000006 mm², up to 9.76242733001709 mm above the target" },
            { "code": "gouge", "severity": "block", "file": 1, "line": 109, "column": 1,
              "at": [29.801, 29.801, -4.0],
              "message": "the cutter reaches 9.002500000000001 mm into the part (tip inside the solid)" },
        ],
        "counts": {},
    });
    let diagnostics = [
        json!({ "severity": "warning", "code": "unreachable",
                "message": "about 1.9300000000000002 mm² of region 0 the tool cannot reach, left uncut near (68.48675324675325, 11.513246753246754)",
                "location": { "kind": "job", "pointer": "/setups/0/operations/0/geometry" } }),
        json!({ "severity": "warning", "code": "p", "message": "a point",
                "location": { "kind": "point", "at": [1.23456, 2.0, 3.0] } }),
    ];
    let r = build(&job(), Some(&report), None, &diagnostics, None);
    let shown: Vec<String> = r.findings.iter().map(Finding::display).collect();
    assert_eq!(
        shown,
        [
            "The cutter reaches 9 mm into the part (tip inside the solid), at X 29.8 Y 29.8 Z -4, \
             line 109 of file 2.",
            "Unexpected leftover: 416 mm², up to 9.76 mm above the target, at X 62.03 Y 2.5 Z \
             -14.24.",
            "About 1.93 mm² of region 0 the tool cannot reach, left uncut near (68.49, 11.51).",
            "A point, at X 1.23 Y 2 Z 3.",
        ]
    );
    // As reported, unrounded, in the text.
    assert!(
        r.findings[1]
            .text()
            .contains("416.00000000000006 mm², up to 9.76242733001709 mm")
    );
    assert!(r.findings[1].text().contains("62.025000000000006"));
}

/// A finding on a line names its file as the report and `job.run` do (`files[].name`): `3.T1`
/// when a tool comes back, `T2` when each tool has one file; a report without the names says
/// the file by its place.
#[test]
fn a_finding_names_its_file_as_the_report_does() {
    let finding = json!({ "code": "gouge", "severity": "block", "file": 2, "line": 40,
                          "column": 1, "message": "the cutter reaches into the part" });
    let named = |names: &[&str]| {
        let files: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
        let report = json!({ "pass": false, "findings": [finding.clone()], "counts": {},
                             "files": files });
        build(&job(), Some(&report), None, &[], None).findings[0].clone()
    };
    let f = named(&["1.T1", "2.T2", "3.T1"]);
    assert_eq!(f.file.as_deref(), Some("3.T1"));
    assert_eq!(
        f.display(),
        "The cutter reaches into the part, at line 40 of file 3.T1."
    );
    assert_eq!(f.place.as_deref(), Some("file 3.T1 line 40"));
    let f = named(&["T1", "T2", "T7"]);
    assert_eq!(
        f.display(),
        "The cutter reaches into the part, at line 40 of file T7."
    );
    // Not named (or out of the list): its place, 1-based.
    for names in [&[][..], &["T1"][..], &["T1", "T2", ""][..]] {
        let f = named(names);
        assert_eq!(f.file, None, "{names:?}");
        assert_eq!(
            f.display(),
            "The cutter reaches into the part, at line 40 of file 3."
        );
    }
}

/// Grouped by operation and kind, with the counts kept: every finding in exactly one group, in
/// the report's order (worst first) within it, a kind's unlisted findings in its whole-program
/// group, and the groups' counts adding up to the report's counts per kind and per level.
#[test]
fn groups_by_operation_and_kind_keep_the_counts() {
    let f = |code: &str, sev: &str, file: u32, line: u32, depth: f64| {
        json!({ "code": code, "severity": sev, "file": file, "line": line, "column": 1,
                "at": [1.0, 2.0, -depth], "message": format!("{code} {depth}") })
    };
    let report = json!({
        "pass": false,
        "findings": [
            // The report's order: severity, code, then worst first.
            f("gouge", "block", 0, 40, 9.0),
            f("gouge", "block", 0, 12, 7.0),
            f("gouge", "block", 0, 41, 5.0),
            f("gouge", "block", 0, 3, 4.0),
            f("rapid_contact", "block", 0, 15, 2.0),
            f("unexpected_leftover", "warn", 0, 0, 1.0),
            f("unexpected_leftover", "warn", 0, 0, 0.5),
        ],
        "counts": { "gouge": 30, "rapid_contact": 1, "unexpected_leftover": 2 },
    });
    // op-1 wrote lines 10–20, op-2 lines 30–50; line 3 is the preamble's.
    let ops = json!([
        { "op": "op-1", "file": 0, "first": 10, "last": 20 },
        { "op": "op-2", "file": 0, "first": 30, "last": 50 },
    ]);
    let diagnostics = [
        json!({ "severity": "warning", "code": "unreachable", "message": "corner",
                "location": { "kind": "job", "pointer": "/setups/0/operations/1/geometry",
                              "at": [5.0, 6.0, -2.0] } }),
        json!({ "severity": "warning", "code": "unreachable", "message": "slot",
                "location": { "kind": "job", "pointer": "/setups/0/operations/0/geometry" } }),
    ];
    let r = build(&job(), Some(&report), Some(&ops), &diagnostics, None);
    let groups = r.groups();
    let shape: Vec<(Level, Option<&str>, &str, usize, u64)> = groups
        .iter()
        .map(|g| {
            (
                g.level,
                g.op.as_deref(),
                g.code.as_str(),
                g.listed.len(),
                g.unlisted,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            (Level::Block, Some("op-1"), "gouge", 1, 0),
            (Level::Block, Some("op-1"), "rapid_contact", 1, 0),
            (Level::Block, Some("op-2"), "gouge", 2, 0),
            // The preamble's line and the 26 the report does not list.
            (Level::Block, None, "gouge", 1, 26),
            (Level::Warning, Some("op-1"), "unreachable", 1, 0),
            (Level::Warning, Some("op-2"), "unreachable", 1, 0),
            (Level::Warning, None, "unexpected_leftover", 2, 0),
        ]
    );
    // Every finding in exactly one group, in the report's order within it.
    let mut seen: Vec<usize> = groups.iter().flat_map(|g| g.listed.clone()).collect();
    for g in &groups {
        assert!(g.listed.windows(2).all(|w| w[0] < w[1]), "{g:?}");
    }
    seen.sort_unstable();
    assert_eq!(seen, (0..r.findings.len()).collect::<Vec<_>>());
    // Each heading names the kind, the operation (or the whole program) and the count.
    let headings: Vec<String> = groups.iter().map(|g| r.group_heading(g)).collect();
    assert_eq!(
        headings[0],
        "Gouge into the part · op-1 · pocket · flat6 (1)"
    );
    assert_eq!(headings[3], "Gouge into the part · whole program (27)");
    assert_eq!(headings[6], "Material left over · whole program (2)");
    // The worst of op-2's gouges first.
    assert_eq!(r.findings[groups[2].listed[0]].message, "gouge 9");
    // The counts add up: per kind to the report's counts, per level to the totals.
    for (code, n) in report["counts"].as_object().unwrap() {
        let sum: u64 = groups
            .iter()
            .filter(|g| g.code == *code)
            .map(Group::count)
            .sum();
        assert_eq!(sum, n.as_u64().unwrap(), "{code}");
    }
    for level in Level::ALL {
        let sum: u64 = groups
            .iter()
            .filter(|g| g.level == level)
            .map(Group::count)
            .sum();
        assert_eq!(sum, r.total(level), "{level:?}");
    }
    assert_eq!(r.total(Level::Block), 31);
    assert_eq!(r.total(Level::Warning), 4);
    assert_eq!(
        Verdict::of(Err("verification_failed"), &r).words(),
        "failed with 31 blocking findings"
    );
}

/// Every kind of finding the oracle reports has its sentence on what it means for the part
/// (`oracle::report::code`, read from its source), and every sentence is one plain sentence.
#[test]
fn every_oracle_finding_has_a_sentence_for_the_part() {
    let source = include_str!("../../../oracle/src/report.rs");
    let module = source
        .split("pub mod code {")
        .nth(1)
        .and_then(|s| s.split("\n}").next())
        .unwrap();
    let codes: Vec<&str> = module
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub const "))
        .filter_map(|l| l.split('"').nth(1))
        .collect();
    assert!(codes.len() >= 20, "{codes:?}");
    for code in &codes {
        assert!(
            PART_EFFECTS.iter().any(|(c, _)| c == code),
            "no sentence for {code}"
        );
    }
    for (code, s) in PART_EFFECTS {
        assert!(
            s.ends_with('.') && s.matches(". ").count() == 0,
            "{code}: {s}"
        );
        assert!(!s.contains('`') && !s.contains('_'), "{code}: {s}");
        assert_eq!(part_effect(code), Some(*s));
    }
    // Other codes: their explanation.
    assert_eq!(
        part_effect("verify_part"),
        crate::messages::explanation("verify_part").map(|x| x.meaning)
    );
    assert_eq!(kind_title("gouge"), "Gouge into the part");
    assert_eq!(kind_title("no_such_code"), "no_such_code");
}

/// The cycle-time estimate in words (M4.10): the total, the split, counted tool changes; the
/// tooltip names each operation by its label.
#[test]
fn cycle_time_in_words() {
    assert_eq!(duration(42.54), "42.5 s");
    assert_eq!(duration(408.546), "6 min 49 s");
    assert_eq!(duration(3725.0), "1 h 02 min");
    let t = json!({
        "total_s": 408.546, "cutting_s": 396.773, "rapid_s": 5.773, "dwell_s": 6.0,
        "tool_changes": 1, "pauses": 0,
        "ops": [{ "op": "op-1", "seconds": 140.0 }, { "op": "gone", "seconds": 260.0 }],
        "other_s": 8.546,
        "model": { "rapid_cap_mm_min": 5000.0, "corner_tolerance_mm": 0.01 }
    });
    assert_eq!(
        cycle_time_words(&t).unwrap(),
        "Estimated cycle time 6 min 49 s: cutting 6 min 37 s, rapids 5.8 s, dwells 6.0 s, \
         1 tool change (not timed)"
    );
    let details = cycle_time_details(&t, &[("op-1".into(), "op-1 · facing · flat12".into())]);
    let lines: Vec<&str> = details.lines().collect();
    assert_eq!(lines[0], "op-1 · facing · flat12: 2 min 20 s");
    assert_eq!(lines[1], "gone: 4 min 20 s");
    assert_eq!(lines[2], "Preamble, tool changes and end: 8.5 s");
    assert!(lines[3].contains("5000.0 mm/min") && lines[3].contains("0.01 mm"));
    // No estimate, no words; an empty split is just the total.
    assert_eq!(cycle_time_words(&Value::Null), None);
    assert_eq!(
        cycle_time_words(&json!({ "total_s": 0.0 })).unwrap(),
        "Estimated cycle time 0.0 s"
    );
}

/// The oracle's radial engagement per operation (M4.1): one line each, in the report's order,
/// with the operation's label, the largest engagement and its line and file, the ramps and
/// helices apart, the target when the operation has one; the moves of no operation last. An
/// entry that does not read is left out, and a report without the section shows none.
#[test]
fn engagement_reads_one_line_per_operation() {
    let report = json!({
        "pass": true, "findings": [], "counts": {}, "metrics": {},
        "files": [{ "name": "T1" }, { "name": "T2" }],
        "engagement": {
            "edge_offset_mm": 0.035,
            "operations": [
                { "name": "op-1", "cutting_moves": 134,
                  "max": { "deg": 180.0, "file": 0, "line": 33, "column": 1 },
                  "descending_max": { "deg": 180.0, "file": 0, "line": 32, "column": 1 } },
                { "name": "op-2", "cutting_moves": 18, "target_deg": 90.0, "limit_deg": 95.0,
                  "max": { "deg": 66.7627, "file": 1, "line": 90, "column": 1 } },
                { "name": "gone", "cutting_moves": 0 },
                { "cutting_moves": 3 },
            ],
            "outside_operations": { "cutting_moves": 2,
                "max": { "deg": 12.04, "file": 5, "line": 7, "column": 1 } },
        },
    });
    let r = build(&job(), Some(&report), None, &[], None);
    let lines: Vec<String> = r.engagement.iter().map(|e| r.engagement_words(e)).collect();
    assert_eq!(
        lines,
        [
            "op-1 · pocket · flat6: largest engagement 180° at line 33 of file T1; ramps and \
             helices 180°",
            "op-2 · profile · flat6: largest engagement 66.8° at line 90 of file T2; target 90°",
            "gone: no level cut",
            "Moves of no operation: largest engagement 12° at line 7 of file 6",
        ]
    );
    assert_eq!(r.findings, []);
    let plain = json!({ "pass": true, "findings": [], "counts": {}, "metrics": {} });
    assert_eq!(build(&job(), Some(&plain), None, &[], None).engagement, []);
    assert_eq!(
        (degrees(171.27), degrees(179.96), degrees(0.04)),
        ("171.3°".to_owned(), "180°".to_owned(), "0°".to_owned())
    );
}
