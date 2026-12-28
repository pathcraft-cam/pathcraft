//! The FluidNC reader profile under the oracle (M5.22, oracle.md §2 step 1): hand-written
//! FluidNC programs, accepted and rejected, each finding at its line.

mod common;
use common::*;
use pathcraft_gcode::Profile;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// A 20 × 20 plate faced 5 mm down, read with the FluidNC profile; T1 is the 6 mm flat cutter.
fn plate() -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp.dialect = Profile::fluidnc();
    inp
}

/// The test preamble with `head` lines put after the spindle start, then a move over the
/// plate, then the test postamble.
fn with(head: &[&str], body: &[&str]) -> Vec<String> {
    let mut l: Vec<String> = PREAMBLE.iter().map(|s| s.to_string()).collect();
    l.extend(head.iter().map(|s| s.to_string()));
    l.push("G0 X5 Y5".to_owned());
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(POSTAMBLE.iter().map(|s| s.to_string()));
    l
}

#[test]
fn a_fluidnc_program_passes_the_reader() {
    let l = with(
        &[
            "; a comment to the end of the line",
            "(MSG plate, 6 mm cutter)",
        ],
        &[],
    );
    let r = verify(&text(&l), &plate());
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::PARSE_ERROR), 0);
    assert_eq!(r.count(code::UNSUPPORTED_CONSTRUCT), 0);
}

/// S is 0 after M6: a spindle that runs on through the tool change, or is restarted without
/// an S word, is below the machine's lowest speed, and the finding is at that line.
#[test]
fn a_spindle_without_a_new_s_after_m6_is_blocked_at_its_line() {
    // Running through the change.
    let l = with(&["T1 M6"], &[]);
    let r = verify(&text(&l), &plate());
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::RPM_LIMIT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "T1 M6"));
    // Stopped, changed, restarted with a bare M3.
    let l = with(&["M5", "T1 M6", "M3"], &[]);
    let r = verify(&text(&l), &plate());
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::RPM_LIMIT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "M3"));
    // Restarted with its S: passes.
    let l = with(&["M5", "T1 M6", "M3 S12000"], &[]);
    let r = verify(&text(&l), &plate());
    assert!(r.pass, "{:?}", blocks(&r));
    // The same lines keep their S on RS274NGC.
    let mut ngc = plate();
    ngc.dialect = Profile::rs274ngc();
    let l = with(&["M5", "T1 M6", "M3"], &[]);
    let r = verify(&text(&l), &ngc);
    assert_eq!(r.count(code::RPM_LIMIT), 0, "{:?}", blocks(&r));
}

/// What the profile cannot judge fails the program at its line: nothing is skipped.
#[test]
fn what_the_reader_cannot_judge_fails_the_program_at_its_line() {
    for bad in [
        "G90.1",
        "G61",
        "G64",
        "M1",
        "M7.1",
        "M61 Q1",
        "M62 P0",
        "M73",
        "G43.1 Z0.25",
        "G38.6 Z-20 F80",
        "#<depth>=5",
        "G0 X[2+3]",
        "o100 if [#5399]",
        "$H",
        "G53 Z-1",
    ] {
        let l = with(&[], &[bad]);
        let r = verify(&text(&l), &plate());
        assert!(!r.pass, "{bad}");
        let f: Vec<_> = r.with_code(code::PARSE_ERROR).collect();
        assert_eq!(f.len(), 1, "{bad}: {:?}", blocks(&r));
        assert_eq!(f[0].line, line_of(&l, bad), "{bad}");
    }
}

/// An arc whose radii differ by more than the profile's tolerance fails at its line; one
/// within it reads.
#[test]
fn an_arc_past_the_radius_tolerance_fails_at_its_line() {
    let arc = |y: &str| format!("G3 X5 Y{y} Z5 I-10 J0 F600");
    let run = |y: &str| {
        let a = arc(y);
        let l = with(&[], &["G0 X15 Y5", &a]);
        (verify(&text(&l), &plate()), line_of(&l, &a))
    };
    let (r, _) = run("15.0019");
    assert_eq!(r.count(code::PARSE_ERROR), 0, "{:?}", blocks(&r));
    let (r, line) = run("15.0021");
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::PARSE_ERROR).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line);
    assert_eq!(f[0].detail.as_deref(), Some("E-ARC-RADIUS"));
}

/// The controller's arc tolerance (D94): a machine stating one above `tol.gouge` (0.01 mm) is
/// blocked, since its controller could cut an arc inside the part by more than the verifier
/// allows; at the limit the program passes as before; a value that is not finite and above 0
/// is `invalid_input`. None stated: `a_chord_cutting_controller_needs_its_arc_tolerance`.
#[test]
fn an_arc_tolerance_above_the_gouge_tolerance_is_blocked() {
    let l = with(&[], &["G1 Z1 F300", "G2 X15 Y5 I5 J0", "G0 Z5"]);
    let run = |t: Option<f64>| {
        let mut inp = plate();
        inp.dialect = Profile::fluidnc().with_arc_tolerance(t);
        verify(&text(&l), &inp)
    };
    let at = run(Some(0.01));
    assert!(at.pass, "{:?}", blocks(&at));
    assert_eq!(at.count(code::ARC_TOLERANCE), 0);
    let past = run(Some(0.0101));
    assert!(!past.pass);
    let f: Vec<_> = past.with_code(code::ARC_TOLERANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&past));
    assert_eq!(f[0].value, Some(0.0101));
    assert_eq!(f[0].limit, Some(0.01));
    for bad in [0.0, -0.001, f64::NAN, f64::INFINITY] {
        let r = run(Some(bad));
        assert!(!r.pass, "{bad}");
        assert_eq!(r.count(code::INVALID_INPUT), 1, "{bad}: {:?}", blocks(&r));
    }
}

/// A controller that cuts arcs as line segments (`Profile::arc_chords`: FluidNC, Smoothieware,
/// Makera, GRBL 1.1) to an accuracy the machine does not state (D94, D112): the first arc of
/// the file is a block at its line, once however many arcs follow, since the cut arc could lie
/// inside the part by any amount. Stated (at most `tol.gouge`), the arcs pass; a file without
/// arcs passes with none stated. On GRBL the block names `$12`. RS274NGC does not set
/// `arc_chords`.
#[test]
fn a_chord_cutting_controller_needs_its_arc_tolerance() {
    let arcs = ["G1 Z1 F300", "G2 X15 Y5 I5 J0", "G3 X5 Y5 I-5 J0", "G0 Z5"];
    let lines = |p: &Profile, body: &[&str]| {
        let mut l = vec![
            "; PathCraft test program".to_owned(),
            "G21".to_owned(),
            if p.id == "makera" {
                "G17 G90"
            } else {
                "G17 G90 G94"
            }
            .to_owned(),
            "G54".to_owned(),
            "G0 Z5".to_owned(),
            "M3 S18000".to_owned(),
            "G0 X5 Y5".to_owned(),
        ];
        l.extend(body.iter().map(|s| s.to_string()));
        l.extend(["G0 Z5", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
        if p.id == "smoothieware" {
            l.pop(); // M30 deletes a file on Smoothieware (D101).
        }
        l
    };
    let run = |p: Profile, body: &[&str]| {
        let l = lines(&p, body);
        let mut inp = plate();
        inp.dialect = p;
        (verify(&text(&l), &inp), l)
    };
    for p in [
        Profile::fluidnc(),
        Profile::smoothieware(),
        Profile::makera(),
        Profile::grbl_1_1(),
    ] {
        assert!(p.arc_chords, "{}", p.id);
        let (r, l) = run(p.clone(), &arcs);
        assert!(!r.pass, "{}", p.id);
        let f: Vec<_> = r.with_code(code::ARC_TOLERANCE).collect();
        assert_eq!(f.len(), 1, "{}: {:?}", p.id, blocks(&r));
        assert_eq!(f[0].line, line_of(&l, "G2 X15 Y5 I5 J0"), "{}", p.id);
        assert_eq!(f[0].limit, Some(0.01));
        assert!(
            f[0].message.contains("arc_tolerance_mm"),
            "{}",
            f[0].message
        );
        assert_eq!(blocks(&r).len(), 1, "{}: {:?}", p.id, blocks(&r));
        for t in [0.002, 0.01] {
            let (r, _) = run(p.clone().with_arc_tolerance(Some(t)), &arcs);
            assert!(r.pass, "{} {t}: {:?}", p.id, blocks(&r));
            assert_eq!(r.count(code::ARC_TOLERANCE), 0);
        }
        let (r, _) = run(p.clone(), &["G1 Z1 F300", "G1 X15", "G0 Z5"]);
        assert!(r.pass, "{} without arcs: {:?}", p.id, blocks(&r));
    }
    let p = Profile::rs274ngc();
    assert!(!p.arc_chords, "{}", p.id);
    let (r, _) = run(p.clone(), &arcs);
    assert_eq!(
        r.count(code::ARC_TOLERANCE),
        0,
        "{}: {:?}",
        p.id,
        blocks(&r)
    );
}

/// D112: a GRBL 1.1 file with arcs, on a machine that states no arc tolerance, is blocked at
/// its first arc, and the block names `$12`, the GRBL setting to state. GRBL's documented
/// default (0.002 mm) is not assumed. The other chord-cutting profiles record no setting name.
#[test]
fn a_grbl_file_with_arcs_and_no_stated_tolerance_is_blocked_naming_12() {
    let l: Vec<String> = [
        "; PathCraft test program",
        "G21",
        "G17 G90 G94",
        "G54",
        "G0 Z5",
        "M3 S18000",
        "G0 X5 Y5",
        "G1 Z1 F300",
        "G1 X10",
        "G2 X20 Y5 I5 J0",
        "G3 X10 Y5 I-5 J0",
        "G0 Z5",
        "M5",
        "M30",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut inp = plate();
    inp.dialect = Profile::grbl_1_1();
    assert_eq!(inp.dialect.arc_tolerance_mm, None);
    let r = verify(&text(&l), &inp);
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::ARC_TOLERANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "G2 X20 Y5 I5 J0"));
    assert!(f[0].message.contains("`$12`"), "{}", f[0].message);
    assert!(f[0].message.contains("grbl-1.1"), "{}", f[0].message);
    assert_eq!(blocks(&r).len(), 1, "{:?}", blocks(&r));
    // Stated, at GRBL's default, the same file passes.
    inp.dialect = Profile::grbl_1_1().with_arc_tolerance(Some(0.002));
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    for p in [
        Profile::fluidnc(),
        Profile::smoothieware(),
        Profile::makera(),
    ] {
        assert_eq!(p.arc_tolerance_setting, None, "{}", p.id);
    }
}
