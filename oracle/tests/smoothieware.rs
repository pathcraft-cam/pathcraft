//! The Smoothieware and Makera reader profiles under the oracle (M1.19, oracle.md §2 step 1):
//! hand-written programs, accepted and rejected, each finding at its line.

mod common;
use common::*;
use pathcraft_gcode::Profile;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// A 20 × 20 plate faced 5 mm down, read with `profile`; T1 is the 6 mm flat cutter.
fn plate(profile: Profile) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp.dialect = profile;
    inp
}

/// Smoothieware as it reads once a file may end without an end word: an open owner question
/// (D101), until whose answer the profile passes no program
/// (`smoothieware_passes_no_program_until_its_end_is_decided`).
fn smoothieware_no_end() -> Profile {
    Profile {
        end_required: false,
        ..Profile::smoothieware()
    }
}

fn profiles() -> [Profile; 2] {
    [smoothieware_no_end(), Profile::makera()]
}

/// A program of the words `profile` documents: the modes, the spindle, a move over the plate,
/// `body`, and the end. Makera's page has no G94 and ends with M30; Smoothieware's has G94
/// and no end word.
fn with(profile: &Profile, body: &[&str]) -> Vec<String> {
    let makera = profile.id == "makera";
    let mut l = vec![
        "; PathCraft test program".to_owned(),
        "G21".to_owned(),
        if makera { "G17 G90" } else { "G17 G90 G94" }.to_owned(),
        "G54".to_owned(),
        "G0 Z5".to_owned(),
        "M3 S18000".to_owned(),
        "G0 X5 Y5".to_owned(),
    ];
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(["G0 Z5", "M5", "M9"].iter().map(|s| s.to_string()));
    if makera {
        l.push("M30".to_owned());
    }
    l
}

/// The one parse error of a failed report: its line and the reader's code.
fn parse_error(r: &pathcraft_oracle::Report, what: &str) -> (usize, String) {
    assert!(!r.pass, "{what}");
    let f: Vec<_> = r.with_code(code::PARSE_ERROR).collect();
    assert_eq!(f.len(), 1, "{what}: {:?}", blocks(r));
    (f[0].line, f[0].detail.clone().unwrap_or_default())
}

#[test]
fn a_documented_program_passes_the_reader() {
    for p in profiles() {
        let l = with(
            &p,
            &["G4 P0.5 ; a dwell, and a comment to the end of the line"],
        );
        let r = verify(&text(&l), &plate(p.clone()));
        assert!(r.pass, "{}: {:?}", p.id, blocks(&r));
        assert_eq!(r.count(code::PARSE_ERROR), 0);
        assert_eq!(r.count(code::UNSUPPORTED_CONSTRUCT), 0);
    }
}

/// What the documentation does not state fails the program at its line: nothing is skipped.
#[test]
fn what_the_documentation_does_not_state_fails_the_program_at_its_line() {
    for p in profiles() {
        for bad in [
            "(a comment in parentheses)",
            "G0 X6 (rapid)",
            "g0 X6",
            "N10 G0 X6",
            "%",
            "X6",
            "G0 X6 F3000",
            "F300",
            "G91.1",
            "G90.1",
            "G40",
            "G49",
            "G80",
            "G93",
            "G61",
            "G64",
            "G30",
            "G53 G0 Z0",
            "T1",
            "T1 M6",
            "M0",
            "M1",
            "M2",
            "M4 S1000",
            "M8",
            "G43.2 Z0.05",
            "G38.2 Z-10",
            "G32 R1 X0 Y0 A10 B10 H2",
            "M600",
            "M491",
            "G2 X5 Y5 I1 J0 P2 F300",
            "$H",
        ] {
            let l = with(&p, &[bad]);
            let r = verify(&text(&l), &plate(p.clone()));
            let what = format!("{bad} ({})", p.id);
            assert_eq!(parse_error(&r, &what).0, line_of(&l, bad), "{what}");
        }
    }
    // Listed by one page only.
    for (bad, refused_by) in [
        ("G94", "makera"),
        ("G3 X15 Y5 R5 F300", "makera"),
        ("M7", "smoothieware"),
    ] {
        for p in profiles() {
            let l = with(&p, &[bad]);
            let r = verify(&text(&l), &plate(p.clone()));
            if p.id == refused_by {
                let what = format!("{bad} ({})", p.id);
                assert_eq!(parse_error(&r, &what).0, line_of(&l, bad), "{what}");
            } else {
                assert_eq!(r.count(code::PARSE_ERROR), 0, "{bad}: {:?}", blocks(&r));
            }
        }
    }
}

/// M30 ends a Makera program; on stock Smoothieware it deletes a file, so the program fails
/// at that line.
#[test]
fn m30_is_the_end_on_makera_and_a_finding_on_smoothieware() {
    let p = smoothieware_no_end();
    let mut l = with(&p, &[]);
    l.push("M30".to_owned());
    let r = verify(&text(&l), &plate(p));
    let (line, detail) = parse_error(&r, "M30 (smoothieware)");
    assert_eq!(line, l.len());
    assert_eq!(detail, "E-UNSUPPORTED");
    let p = Profile::makera();
    let l = with(&p, &[]);
    assert_eq!(l.last().map(String::as_str), Some("M30"));
    let r = verify(&text(&l), &plate(p));
    assert!(r.pass, "{:?}", blocks(&r));
}

/// Until D101 says how a stock Smoothieware file ends, the profile passes none: a file without
/// an end word fails at its last line, and M2 and M30 fail at theirs.
#[test]
fn smoothieware_passes_no_program_until_its_end_is_decided() {
    let p = Profile::smoothieware();
    let l = with(&p, &[]);
    let r = verify(&text(&l), &plate(p.clone()));
    let (line, detail) = parse_error(&r, "no end word");
    assert_eq!(line, l.len());
    assert_eq!(detail, "E-UNSUPPORTED");
    for end in ["M2", "M30"] {
        let mut l = with(&p, &[]);
        l.push(end.to_owned());
        let r = verify(&text(&l), &plate(p.clone()));
        assert_eq!(parse_error(&r, end).0, l.len(), "{end}");
    }
}

/// G28 parks, homes or goes to a clearance position by the controller's setup, and a
/// parenthesis after the program end may be run by the controller: block findings at their
/// lines.
#[test]
fn g28_and_text_after_the_end_block() {
    for p in profiles() {
        // After the last move: the position after G28 is unknown to the reader.
        let mut l = with(&p, &[]);
        let at = l.len() - usize::from(p.id == "makera");
        l.insert(at, "G28".to_owned());
        let r = verify(&text(&l), &plate(p.clone()));
        assert!(!r.pass, "{}", p.id);
        let f: Vec<_> = r.with_code(code::UNSUPPORTED_CONSTRUCT).collect();
        assert!(
            f.iter()
                .any(|f| f.line == line_of(&l, "G28") && f.detail.as_deref() == Some("W-G28")),
            "{}: {:?}",
            p.id,
            blocks(&r)
        );
    }
    let p = Profile::makera();
    let mut l = with(&p, &[]);
    l.push("(G0 Z-50)".to_owned());
    let r = verify(&text(&l), &plate(p));
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::UNSUPPORTED_CONSTRUCT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, l.len());
    assert_eq!(f[0].detail.as_deref(), Some("W-AFTEREND"));
}

/// An arc whose radii differ by more than the profile's tolerance fails at its line; one
/// within it reads.
#[test]
fn an_arc_past_the_radius_tolerance_fails_at_its_line() {
    for p in profiles() {
        let arc = |y: &str| format!("G3 X5 Y{y} Z5 I-10 J0 F600");
        let run = |y: &str| {
            let a = arc(y);
            let l = with(&p, &["G0 X15 Y5", &a]);
            (verify(&text(&l), &plate(p.clone())), line_of(&l, &a))
        };
        let (r, _) = run("15.0019");
        assert_eq!(r.count(code::PARSE_ERROR), 0, "{:?}", blocks(&r));
        let (r, line) = run("15.0021");
        let (at, detail) = parse_error(&r, p.id);
        assert_eq!(at, line);
        assert_eq!(detail, "E-ARC-RADIUS");
    }
}
