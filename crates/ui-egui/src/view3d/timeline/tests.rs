//! Tests of the playback's timeline (M2b.22) without a GPU or a window: the spans follow the
//! operations' lines, the marks the findings' steps, and positions map to the timeline and back.

use super::*;
use crate::view3d::playback::SimFile;
use crate::view3d::scene::PathPoint;

/// A program of one file whose steps run `lines`.
fn data(lines: &[u32]) -> SimData {
    let n = lines.len();
    SimData {
        setup: "top".into(),
        pass: true,
        files: vec![SimFile {
            name: "T1".into(),
            tool: Some(1),
        }],
        tools: Vec::new(),
        points: vec![
            PathPoint {
                tip: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
            };
            n + 1
        ],
        classes: vec![0; n],
        step_ends: (1..=n as u32).collect(),
        step_files: vec![0; n],
        step_lines: lines.to_vec(),
        tool_changes: vec![(0, 1)],
        max_stocks: 16,
        ..SimData::default()
    }
}

fn ops(runs: &[(&str, usize, usize, usize)]) -> Vec<OpLines> {
    runs.iter()
        .map(|&(label, file, first, last)| OpLines {
            label: label.into(),
            file,
            first,
            last,
        })
        .collect()
}

fn finding(line: usize, blocking: bool) -> FindingLine {
    FindingLine {
        file: 0,
        line,
        blocking,
        text: format!("line {line}"),
    }
}

/// The steps fall into the operations whose lines hold their lines, in program order; the
/// steps of no operation's lines (before, between and after them) belong to none.
#[test]
fn the_spans_follow_the_operations_lines() {
    let d = data(&[3, 4, 5, 6, 8, 9, 10, 12, 13, 14]);
    let source = TimelineSource {
        setup: "top".into(),
        ops: ops(&[("rough · Pocket", 0, 4, 6), ("finish · Profile", 0, 9, 13)]),
        findings: Vec::new(),
    };
    let t = Timeline::build(&d, Some(&source));
    assert_eq!(t.steps, 10);
    assert_eq!(t.labels, ["rough · Pocket", "finish · Profile"]);
    let span = |from, to, op| Span { from, to, op };
    assert_eq!(
        t.spans,
        [
            span(0, 1, None),
            span(1, 4, Some(0)),
            span(4, 5, None),
            span(5, 9, Some(1)),
            span(9, 10, None),
        ]
    );
    // Every step of an operation's span runs one of its lines.
    for s in &t.spans {
        for i in s.from..s.to {
            let line = d.step_lines[i] as usize;
            match s.op {
                Some(o) => {
                    let r = &source.ops[o];
                    assert!(r.first <= line && line <= r.last, "{i}");
                }
                None => assert!(source.ops.iter().all(|r| line < r.first || r.last < line)),
            }
        }
    }
    // The operation of the step shown: none before the first step and between operations.
    assert_eq!(t.op_at(0), None);
    assert_eq!(t.op_at(1), None);
    assert_eq!(t.op_at(2), Some("rough · Pocket"));
    assert_eq!(t.op_at(4), Some("rough · Pocket"));
    assert_eq!(t.op_at(5), None);
    assert_eq!(t.op_at(6), Some("finish · Profile"));
    assert_eq!(t.op_at(11), None, "past the end");

    // Another file's lines are another operation's.
    let mut two = d.clone();
    two.step_files = vec![0, 0, 0, 0, 0, 1, 1, 1, 1, 1];
    let source = TimelineSource {
        ops: ops(&[("a", 0, 1, 99), ("b", 1, 1, 99)]),
        ..source
    };
    let t = Timeline::build(&two, Some(&source));
    assert_eq!(t.spans, [span(0, 5, Some(0)), span(5, 10, Some(1))]);
}

/// A source for another setup, or none, splits nothing and marks nothing.
#[test]
fn without_the_setups_source_the_steps_are_one_span() {
    let d = data(&[3, 4, 5]);
    let other = TimelineSource {
        setup: "bottom".into(),
        ops: ops(&[("rough · Pocket", 0, 1, 9)]),
        findings: vec![finding(4, true)],
    };
    for t in [Timeline::build(&d, None), Timeline::build(&d, Some(&other))] {
        assert_eq!(
            t.spans,
            [Span {
                from: 0,
                to: 3,
                op: None
            }]
        );
        assert!(t.labels.is_empty() && t.marks.is_empty());
    }
    let empty = Timeline::build(&data(&[]), None);
    assert!(empty.spans.is_empty());
    assert_eq!(empty.op_at(1), None);
}

/// A finding is marked after the step that runs its line, or for a line without a move after
/// the last step before it; blocking marks come last at a position, drawn on top.
#[test]
fn findings_are_marked_at_their_lines_steps() {
    let d = data(&[3, 4, 5, 6, 8, 9, 10, 12, 13, 14]);
    let source = TimelineSource {
        setup: "top".into(),
        ops: Vec::new(),
        findings: vec![finding(12, true), finding(7, false), finding(12, false)],
    };
    let t = Timeline::build(&d, Some(&source));
    let at: Vec<(usize, bool)> = t.marks.iter().map(|m| (m.at, m.blocking)).collect();
    assert_eq!(at, [(4, false), (8, false), (8, true)]);
    for m in &t.marks {
        let line: usize = m.text.trim_start_matches("line ").parse().unwrap();
        assert_eq!(m.at, d.step_of_line(0, line));
    }
    assert_eq!(t.marks_in(5, 8).count(), 2);
    assert_eq!(t.marks_in(0, 3).count(), 0);
}

/// A position maps to its place on the timeline and back; outside it, and for a timeline of
/// no width or a pointer that is no number, the nearest end.
#[test]
fn positions_map_to_the_timeline_and_back() {
    for k in 0..=40 {
        assert_eq!(step_at(10.0, 200.0, 40, x_of(10.0, 200.0, 40, k)), k);
    }
    assert_eq!(step_at(10.0, 200.0, 40, 0.0), 0);
    assert_eq!(step_at(10.0, 200.0, 40, 500.0), 40);
    assert_eq!(step_at(10.0, 200.0, 40, 112.6), 21);
    assert_eq!(step_at(10.0, 0.0, 40, 50.0), 0);
    assert_eq!(step_at(10.0, 200.0, 40, f32::NAN), 0);
    assert_eq!(step_at(10.0, 200.0, 0, 110.0), 0);
    assert_eq!(x_of(10.0, 200.0, 0, 5), 10.0);
    assert_eq!(x_of(10.0, 200.0, 40, 99), 210.0, "past the end is the end");
    // A long program: every step still reachable.
    let steps = 3_000_000;
    assert_eq!(step_at(0.0, 600.0, steps, 600.0), steps);
    assert_eq!(step_at(0.0, 600.0, steps, 300.0), steps / 2);
}
