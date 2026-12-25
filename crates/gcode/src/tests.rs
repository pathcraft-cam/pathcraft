use super::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;

fn machine() -> Machine {
    Machine::three_axis(Vec3::new(0.0, 0.0, 50.0))
}

fn run_with(text: &str, profile: &Profile, m: &Machine) -> Result<Program, Diagnostic> {
    read(text.as_bytes(), profile, m, &Limits::default())
}

fn run(text: &str) -> Result<Program, Diagnostic> {
    run_with(text, &Profile::rs274ngc(), &machine())
}

fn ok(text: &str) -> Program {
    match run(text) {
        Ok(p) => p,
        Err(e) => panic!("unexpected error {e}\n{text}"),
    }
}

/// The error code and line of a failing program.
fn fails(text: &str) -> (&'static str, usize) {
    fails_with(text, &Profile::rs274ngc())
}

fn fails_with(text: &str, profile: &Profile) -> (&'static str, usize) {
    match run_with(text, profile, &machine()) {
        Ok(p) => panic!("expected an error, got {:?}\n{text}", p.events),
        Err(e) => (e.code, e.line),
    }
}

fn warnings(p: &Program) -> Vec<&'static str> {
    p.warnings.iter().map(|w| w.code).collect()
}

fn moves(p: &Program) -> Vec<&EventKind> {
    p.events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| {
            matches!(
                k,
                EventKind::Rapid { .. } | EventKind::Linear { .. } | EventKind::Arc { .. }
            )
        })
        .collect()
}

fn end_of(k: &EventKind) -> Vec3 {
    match k {
        EventKind::Rapid { to, .. } | EventKind::Linear { to, .. } | EventKind::Arc { to, .. } => {
            to.xyz
        }
        _ => panic!("not a move"),
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

// ---- Lexer ----

#[test]
fn lexer_words_comments_and_case() {
    let l = lex(
        b"n10 g1 x1.5 Y-.5 (a comment) z+2 ; tail\n",
        &Profile::rs274ngc(),
        &Limits::default(),
    )
    .unwrap();
    let b = &l.blocks[0];
    assert_eq!(b.line_number, Some(10.0));
    let letters: Vec<u8> = b.words.iter().map(|w| w.letter).collect();
    assert_eq!(letters, b"GXYZ");
    assert_eq!(b.words[2].value, -0.5);
    assert_eq!(b.words[1].column, 8);
    assert_eq!(b.comments.len(), 2);
    assert_eq!(b.comments[0].text, "a comment");
    assert_eq!(b.comments[1].kind, CommentKind::Semicolon);
}

#[test]
fn lexer_errors_carry_line_and_column() {
    let cases: &[(&str, &str, usize)] = &[
        ("G1 X1..2", code::E_NUM, 1),
        ("G1 X", code::E_WORD, 1),
        ("G1 X-", code::E_NUM, 1),
        ("G1 E5", code::E_WORD, 1),
        ("G1 X1 (open", code::E_PAREN, 1),
        ("G1 (a (b) c)", code::E_PAREN, 1),
        ("G1 X1 )", code::E_PAREN, 1),
        ("G1 X#1", code::E_CONSTRUCT, 1),
        ("G1 X[1+2]", code::E_CONSTRUCT, 1),
        ("O100 sub", code::E_CONSTRUCT, 1),
        ("G1 X1 *42", code::E_CONSTRUCT, 1),
        ("G1 X1 N10", code::E_WORD, 1),
        ("G1 X1 \u{e9}", code::E_WORD, 1),
        ("N12345678 G0", code::E_NUM, 1),
        ("G1 X1e5", code::E_WORD, 1),
        ("G1 X99999999999", code::E_NUM, 1),
    ];
    for &(text, c, col_line) in cases {
        let full = format!("G21\n\n{text}\n");
        let (got, line) = fails(&full);
        assert_eq!((got, line), (c, 2 + col_line), "{text}");
    }
    let e = run("G21\nG0 X1 Y2 Q\n").unwrap_err();
    assert_eq!((e.line, e.column), (2, 10));
}

#[test]
fn whitespace_inside_numbers_strict_and_lenient() {
    assert_eq!(fails("G21 G90\nG0 X 1\n").0, code::E_NUM);
    assert_eq!(fails("G21 G90\nG0 X1 0\n").0, code::E_NUM);
    let p = run_with(
        "G21 G90\nG0 x +0. 12 34\n",
        &Profile::rs274ngc().lenient(),
        &machine(),
    )
    .unwrap();
    assert!(close(end_of(moves(&p)[0]), Vec3::new(0.1234, 0.0, 50.0)));
}

#[test]
fn line_endings_cr_lf_crlf() {
    let p = ok("G21 G90\rG0 X1\r\nG0 X2\nG0 X3");
    assert_eq!(moves(&p).len(), 3);
    assert_eq!(p.events.last().unwrap().line, 4);
}

#[test]
fn utf8_only_in_comments() {
    ok("G21 (Fräser ø6)\n");
    assert_eq!(
        run_with("G21 (\u{ff})\n", &Profile::rs274ngc(), &machine()).map(|_| ()),
        Ok(())
    );
    let mut bad = b"G21 (".to_vec();
    bad.extend([0xff, b')', b'\n']);
    let e = read(&bad, &Profile::rs274ngc(), &machine(), &Limits::default()).unwrap_err();
    assert_eq!(e.code, code::E_WORD);
}

#[test]
fn percent_delimiters() {
    let p = ok("%\nG21 G90\nG0 X1\n%\nG0 X99 garbage\n");
    assert_eq!(moves(&p).len(), 1);
    assert_eq!(warnings(&p), [code::W_AFTEREND]);
    assert_eq!(fails("%\nG21\nG0 X1\n"), (code::E_PERCENT, 1));
    assert_eq!(fails("G21\n%\n"), (code::E_PERCENT, 2));
    assert_eq!(fails("%header\nG21\n").0, code::E_PERCENT);
    let p = run_with("%header\nG21\n", &Profile::rs274ngc().lenient(), &machine()).unwrap();
    assert_eq!(warnings(&p), [code::W_PCTCOMMENT]);
}

#[test]
fn line_numbers() {
    let p = ok("N1 G21\nN123456 G90\nN10.5 G17\n");
    assert_eq!(warnings(&p), [code::W_NDIGITS]);
    assert_eq!(p.warnings[0].line, 2);
    assert_eq!(fails("N-1 G21\n").0, code::E_NUM);
}

#[test]
fn caps_are_errors_with_lines() {
    let lim = Limits {
        max_line_len: 20,
        max_lines: 3,
        max_events: 3,
        max_warnings: 2,
    };
    let rd = |t: &str| read(t.as_bytes(), &Profile::rs274ngc(), &machine(), &lim);
    let e = rd("G21\nG0 X1 Y1 Z1 (a long comment)\n").unwrap_err();
    assert_eq!((e.code, e.line), (code::E_LIMIT, 2));
    let e = rd("G21\n\n\n\n").unwrap_err();
    assert_eq!((e.code, e.line), (code::E_LIMIT, 4));
    let e = rd("G21 G90\nG0 X1\nG0 X2 Y1\n").unwrap_err();
    assert_eq!((e.code, e.line), (code::E_LIMIT, 3));
    let p = rd("/G21\n/G90\n/G17\n").unwrap();
    assert_eq!(
        warnings(&p),
        [code::W_BLOCKDEL, code::W_BLOCKDEL, code::W_LIMIT]
    );
}

// ---- Words and modal groups ----

#[test]
fn duplicate_words_and_modal_group_conflicts() {
    assert_eq!(fails("G21\nG0 X1 X2\n"), (code::E_DUPWORD, 2));
    assert_eq!(fails("G21\nG0 G1 X1\n"), (code::E_DUPWORD, 2));
    assert_eq!(fails("G20 G21\n"), (code::E_DUPWORD, 1));
    assert_eq!(fails("G90 G91\n"), (code::E_DUPWORD, 1));
    assert_eq!(fails("M3 M5\n"), (code::E_DUPWORD, 1));
    assert_eq!(fails("M7 M9\n"), (code::E_DUPWORD, 1));
    assert_eq!(fails("M3 M7 M0 M6 M48\n").0, code::E_DUPWORD);
    // G and M of different groups on one line are fine.
    ok("G21 G17 G90 G94 G54 G40 G49 G80\nT1 M6 M3 S1000 M8\n");
}

#[test]
fn unknown_and_rejected_codes() {
    let cases: &[(&str, &str)] = &[
        ("G21\nG68 X0 Y0 R45\n", code::E_UNSUPPORTED),
        ("G21\nG51 P2\n", code::E_UNSUPPORTED),
        ("G21\nG1.5\n", code::E_UNSUPPORTED),
        ("G21\nM98 P100\n", code::E_UNSUPPORTED),
        ("G21\nG41 D1\n", code::E_COMP),
        ("G21\nG42.1 D6\n", code::E_COMP),
        ("G21\nG43 H1\n", code::E_UNSUPPORTED),
        ("G21\nG43.1 Z1\n", code::E_UNSUPPORTED),
        ("G21\nG43.2 H1\n", code::E_UNSUPPORTED),
        ("G21\nG92 X0\n", code::E_UNSUPPORTED),
        ("G21\nG10 L2 P1 X0\n", code::E_UNSUPPORTED),
        ("G21\nG81 X0 Y0 Z-1 R1 F100\n", code::E_UNSUPPORTED),
        ("G21\nG38.2 Z-10 F10\n", code::E_UNSUPPORTED),
        ("G21\nM48\n", code::E_UNSUPPORTED),
        ("G21\nG28 G0 X1\n", code::E_G0G1),
    ];
    for &(text, c) in cases {
        assert_eq!(fails(text), (c, 2), "{text}");
    }
}

#[test]
fn unused_words_are_errors() {
    assert_eq!(fails("G21 G90\nG0 X1 I5\n"), (code::E_WORD, 2));
    assert_eq!(fails("G21\nG17 P3\n"), (code::E_WORD, 2));
    assert_eq!(fails("G21\nL2\n"), (code::E_WORD, 2));
}

#[test]
fn axis_words_need_a_motion_mode() {
    assert_eq!(fails("G21\nX1\n"), (code::E_G80AXIS, 2));
    assert_eq!(fails("G21\nG0 X1\nG80 X2\n"), (code::E_G80AXIS, 3));
    assert_eq!(fails("G21\nG0 X1\nG80\nX2\n"), (code::E_G80AXIS, 4));
    // Modal motion: axis words alone continue G1.
    let p = ok("G21 G90 F100\nG1 X1\nY2\n");
    assert_eq!(moves(&p).len(), 2);
    assert!(matches!(moves(&p)[1], EventKind::Linear { .. }));
}

// ---- Interpretation ----

#[test]
fn units_inch_converted_to_mm() {
    let p = ok("G20 G90 G94\nG1 X1 Y-0.5 F10\n");
    match moves(&p)[0] {
        EventKind::Linear {
            to, f, feed_mode, ..
        } => {
            assert!(close(to.xyz, Vec3::new(25.4, -12.7, 50.0)));
            assert!((f - 254.0).abs() < 1e-9);
            assert_eq!(*feed_mode, FeedMode::PerMinute);
        }
        k => panic!("{k:?}"),
    }
    // G20 on the line of the coordinates applies before the motion (NIST §3.8).
    let p = ok("G21 G90\nG20 G0 X1\n");
    assert!(close(end_of(moves(&p)[0]), Vec3::new(25.4, 0.0, 50.0)));
}

#[test]
fn units_change_after_motion() {
    assert_eq!(fails("G21 G90\nG0 X1\nG20\n"), (code::E_UNITS_MID, 3));
    ok("G21 G90\nG0 X1\nG21\n");
    run_with(
        "G21 G90\nG0 X1\nG20\n",
        &Profile::rs274ngc().lenient(),
        &machine(),
    )
    .unwrap();
}

#[test]
fn incremental_mode() {
    let p = ok("G21 G91\nG0 X1 Y1\nG0 X1 Z-5\nG90 G0 X0\n");
    let ends: Vec<Vec3> = moves(&p).into_iter().map(end_of).collect();
    assert!(close(ends[0], Vec3::new(1.0, 1.0, 50.0)));
    assert!(close(ends[1], Vec3::new(2.0, 1.0, 45.0)));
    assert!(close(ends[2], Vec3::new(0.0, 1.0, 45.0)));
    // `from` chains to the previous `to`.
    match moves(&p)[1] {
        EventKind::Rapid { from, .. } => assert!(close(from.xyz, ends[0])),
        k => panic!("{k:?}"),
    }
}

fn arc_of(p: &Program) -> (Joints, Joints, Vec3, UnitVec3, bool, u32) {
    match moves(p).last().unwrap() {
        EventKind::Arc {
            from,
            to,
            center,
            normal,
            ccw,
            turns,
            ..
        } => (*from, *to, *center, *normal, *ccw, *turns),
        k => panic!("{k:?}"),
    }
}

#[test]
fn arcs_ijk_incremental() {
    let p = ok("G21 G17 G90 G94 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I-10 J0\n");
    let (from, to, c, n, ccw, turns) = arc_of(&p);
    assert!(close(from.xyz, Vec3::new(10.0, 0.0, 0.0)));
    assert!(close(to.xyz, Vec3::new(0.0, 10.0, 0.0)));
    assert!(close(c, Vec3::ZERO));
    assert!(n.approx_eq(UnitVec3::Z, 1e-12));
    assert!(ccw);
    assert_eq!(turns, 0);
    // Helix with turns, I/J incremental from the start (G91.1).
    let p = ok("G21 G17 G90 G91.1 G94 F100\nG0 X5 Y0 Z0\nG2 Z-3 I-5 P3\n");
    let (_, to, c, _, ccw, turns) = arc_of(&p);
    assert!(close(to.xyz, Vec3::new(5.0, 0.0, -3.0)));
    assert!(close(c, Vec3::new(0.0, 0.0, 0.0)));
    assert!(!ccw);
    assert_eq!(turns, 2);
}

#[test]
fn arcs_absolute_centres_g90_1() {
    let p = ok("G21 G17 G90 G90.1 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I0 J0\n");
    assert!(close(arc_of(&p).2, Vec3::ZERO));
    assert_eq!(
        fails("G21 G17 G90 G90.1 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I0\n"),
        (code::E_ARC_NOOFFSET, 3)
    );
    assert_eq!(
        fails_with("G90.1\n", &Profile::grbl_1_1()),
        (code::E_UNSUPPORTED, 1)
    );
}

#[test]
fn arc_planes() {
    // G18: plane Z-X, normal +Y; G3 from +X to +Z... turns positively about +Y: Z→X.
    let p = ok("G21 G18 G90 F100\nG0 X0 Y0 Z10\nG3 X10 Z0 I0 K-10\n");
    let (_, _, c, n, ccw, _) = arc_of(&p);
    assert!(close(c, Vec3::ZERO));
    assert!(n.approx_eq(UnitVec3::Y, 1e-12));
    assert!(ccw);
    let p = ok("G21 G19 G90 F100\nG0 X0 Y10 Z0\nG2 Y0 Z10 J-10 K0\n");
    let (_, _, c, n, ccw, _) = arc_of(&p);
    assert!(close(c, Vec3::ZERO));
    assert!(n.approx_eq(UnitVec3::X, 1e-12));
    assert!(!ccw);
    // An offset normal to the plane is ignored with a warning where the profile allows it.
    let p = run_with(
        "G21 G17 G90 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I-10 K4\n",
        &Profile::grbl_1_1(),
        &machine(),
    )
    .unwrap();
    assert_eq!(warnings(&p), [code::W_ARC_OFFPLANE]);
    assert_eq!(
        p.warnings[0].message,
        "K is not a centre word of G17 (its centre words are I and J); ignored"
    );
}

fn message(text: &str, profile: &Profile) -> Diagnostic {
    match run_with(text, profile, &machine()) {
        Ok(p) => panic!("expected an error, got {:?}\n{text}", p.events),
        Err(e) => e,
    }
}

/// Issue #12, owner decision: on RS274NGC a centre word for the axis normal to the plane is an
/// error, as LinuxCNC refuses it, and the message names the word and the plane's own words.
#[test]
fn offplane_centre_word_is_an_error_on_rs274ngc() {
    let ngc = Profile::rs274ngc();
    // The issue's reproducer: K on a G17 arc.
    let text = "G21 G17 G90\nG0 X0 Y0 Z5\nG1 Z-1 F300\nG2 X10 Y0 I5 J0 K1 F600\nM2\n";
    let e = message(text, &ngc);
    assert_eq!((e.code, e.line, e.column), (code::E_ARC_OFFPLANE, 4, 17));
    assert_eq!(
        e.message,
        "K is not a centre word of G17 (its centre words are I and J); rs274ngc refuses it"
    );
    // J on G18 and I on G19, with the R format too, and with a value of zero.
    let e = message("G21 G18 G90 F100\nG0 X0 Z0\nG2 X10 Z0 I5 J0\n", &ngc);
    assert_eq!((e.code, e.line), (code::E_ARC_OFFPLANE, 3));
    assert!(
        e.message
            .starts_with("J is not a centre word of G18 (its centre words are I and K)")
    );
    let e = message("G21 G19 G90 F100\nG0 Y0 Z0\nG3 Y10 Z0 J5 I1\n", &ngc);
    assert_eq!((e.code, e.line), (code::E_ARC_OFFPLANE, 3));
    assert!(
        e.message
            .starts_with("I is not a centre word of G19 (its centre words are J and K)")
    );
    let e = message("G21 G17 G90 F100\nG0 X0 Y0\nG2 X10 Y0 R5 K0\n", &ngc);
    assert_eq!(e.code, code::E_ARC_OFFPLANE);
    // The lenient RS274NGC profile refuses it too (it is the controller's verdict).
    assert_eq!(
        fails_with(
            "G21 G17 G90 F100\nG0 X10 Y0\nG3 X0 Y10 I-10 K4\n",
            &ngc.lenient()
        ),
        (code::E_ARC_OFFPLANE, 3)
    );
    // The in-plane words of every plane stay accepted.
    ok("G21 G17 G90 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I-10 J0\n");
    ok("G21 G18 G90 F100\nG0 X0 Y0 Z10\nG3 X10 Z0 I0 K-10\n");
    ok("G21 G19 G90 F100\nG0 X0 Y10 Z0\nG2 Y0 Z10 J-10 K0\n");
}

/// Issue #12: where the out-of-plane word is only a warning, an arc error it causes names it,
/// instead of a bare "arc with zero radius".
#[test]
fn arc_error_after_an_ignored_offplane_word_names_it() {
    let grbl = Profile::grbl_1_1();
    // J is the only centre word given on G18 (I and K missing).
    let e = message("G21 G18 G90 F100\nG0 X0 Z0\nG2 X10 Z0 J5\n", &grbl);
    assert_eq!((e.code, e.line), (code::E_ARC_NOOFFSET, 3));
    assert_eq!(
        e.message,
        "arc without in-plane centre offsets (J is not a centre word of G18 (its centre words \
         are I and K))"
    );
    // The centre lands on the start point once the J word is dropped.
    let e = message("G21 G18 G90 F100\nG0 X0 Z0\nG2 X0 Z0 I0 J5\n", &grbl);
    assert_eq!((e.code, e.line), (code::E_ARC_RADIUS, 3));
    assert!(
        e.message
            .starts_with("arc with zero radius (J is not a centre word of G18")
    );
    // The radii differ once the K word on G17 is dropped.
    let e = message("G21 G17 G90 F100\nG0 X0 Y0\nG2 X10 Y0 I3 K5\n", &grbl);
    assert_eq!(e.code, code::E_ARC_RADIUS);
    assert!(
        e.message
            .ends_with("(K is not a centre word of G17 (its centre words are I and J))")
    );
    // Without an out-of-plane word the message is unchanged.
    let e = message("G21 G17 G90 F100\nG0 X0 Y0\nG2 X0 Y0 I0 J0\n", &grbl);
    assert_eq!(e.message, "arc with zero radius");
}

#[test]
fn arc_errors() {
    let pre = "G21 G17 G90 F100\nG0 X10 Y0 Z0\n";
    let f = |s: &str| fails(&format!("{pre}{s}\n"));
    assert_eq!(f("G3 X0 Y10"), (code::E_ARC_NOOFFSET, 3));
    assert_eq!(f("G3 X0 Y10.01 I-10"), (code::E_ARC_RADIUS, 3));
    assert_eq!(f("G3 X0 Y10 I0 J0"), (code::E_ARC_RADIUS, 3));
    assert_eq!(f("G3 X0 Y10 R10 I-10"), (code::E_ARC_R, 3));
    assert_eq!(f("G3 X10 Y0 R5"), (code::E_ARC_R, 3));
    assert_eq!(f("G3 X0 Y10 R1"), (code::E_ARC_RADIUS, 3));
    assert_eq!(f("G3 X0 Y10 I-10 A5").0, code::UNSUPPORTED_AXIS_MODE);
    assert_eq!(f("G3 X0 Y10 I-10 P0"), (code::E_VALUE, 3));
    assert_eq!(
        fails_with(&format!("{pre}G3 X10 Y0 I-10 P2\n"), &Profile::grbl_1_1()),
        (code::E_ARC_P, 3)
    );
    // Within the tolerance (0.002 mm) is accepted.
    ok(&format!("{pre}G3 X0 Y10.0015 I-10\n"));
    // A full circle: end = start.
    let p = ok(&format!("{pre}G2 I-10\n"));
    let (from, to, _, _, _, _) = arc_of(&p);
    assert_eq!(from, to);
}

#[test]
fn arc_with_rotary_word_is_an_error() {
    let m = Machine {
        start: Joints {
            a: Some(0.0),
            ..Joints::xyz(Vec3::ZERO)
        },
        wcs_origin: None,
    };
    let e = run_with(
        "G21 G17 G90 F100\nG0 X10\nG3 X0 Y10 I-10 A90\n",
        &Profile::rs274ngc(),
        &m,
    )
    .unwrap_err();
    assert_eq!((e.code, e.line), (code::E_ARC_ROTARY, 3));
}

#[test]
fn r_format_arcs() {
    let pre = "G21 G17 G90 F100\nG0 X1 Y0 Z0\n";
    let p = ok(&format!("{pre}G3 X0 Y1 R1\n"));
    assert!(close(arc_of(&p).2, Vec3::ZERO));
    assert!(p.warnings.is_empty());
    // Negative R: the long way round; centre on the other side.
    let p = ok(&format!("{pre}G3 X0 Y1 R-1\n"));
    assert!(close(arc_of(&p).2, Vec3::new(1.0, 1.0, 0.0)));
    let p = ok(&format!("{pre}G2 X0 Y1 R1\n"));
    assert!(close(arc_of(&p).2, Vec3::new(1.0, 1.0, 0.0)));
    // Half circle: ill-conditioned.
    let p = ok(&format!("{pre}G2 X-1 Y0 R1\n"));
    assert_eq!(warnings(&p), [code::W_RARC]);
    assert!(close(arc_of(&p).2, Vec3::ZERO));
}

#[test]
fn wcs_and_planes_are_reported_as_modes() {
    let p = ok("G21 G18 G90 G55\nG19\nG17\n");
    let modes: Vec<Mode> = p
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Mode(m) => Some(m),
            _ => None,
        })
        .collect();
    assert_eq!(
        modes,
        [
            Mode::Plane(Plane::Zx),
            Mode::Units(Units::Mm),
            Mode::Wcs(2),
            Mode::Distance(Distance::Absolute),
            Mode::Plane(Plane::Yz),
            Mode::Plane(Plane::Xy),
        ]
    );
    let p = ok("G59.3\n");
    assert!(matches!(p.events[0].kind, EventKind::Mode(Mode::Wcs(9))));
    // Switching WCS after motion would make the position unknown.
    assert_eq!(fails("G21 G90 G54\nG0 X1\nG55\n"), (code::E_WCS_MID, 3));
    ok("G21 G90 G54\nG0 X1\nG54\n");
}

#[test]
fn g53_needs_the_wcs_origin() {
    assert_eq!(fails("G21 G90\nG53 G0 Z-1\n"), (code::E_G53, 2));
    let m = Machine {
        wcs_origin: Some(Vec3::new(-100.0, -100.0, -50.0)),
        ..machine()
    };
    let p = run_with("G21 G90\nG53 G0 Z-1\n", &Profile::rs274ngc(), &m).unwrap();
    assert!(close(end_of(moves(&p)[0]), Vec3::new(0.0, 0.0, 49.0)));
    assert_eq!(
        run_with("G21 G90\nG53 G2 X1 I1\n", &Profile::rs274ngc(), &m)
            .unwrap_err()
            .code,
        code::E_G53
    );
    assert_eq!(
        run_with("G21 G91\nG53 G0 Z-1\n", &Profile::rs274ngc(), &m)
            .unwrap_err()
            .code,
        code::E_G53
    );
}

#[test]
fn feeds() {
    assert_eq!(fails("G21 G90\nG1 X1\n"), (code::E_FEED, 2));
    assert_eq!(fails("G21 G90 F0\nG1 X1\n"), (code::E_FEED, 2));
    assert_eq!(fails("G21 G90\nG1 X1 F-5\n"), (code::E_VALUE, 2));
    // Inverse time: F per block.
    let p = ok("G21 G90 G93\nG1 X1 F2\n");
    match moves(&p)[0] {
        EventKind::Linear { f, feed_mode, .. } => {
            assert_eq!((*f, *feed_mode), (2.0, FeedMode::InverseTime));
        }
        k => panic!("{k:?}"),
    }
    assert_eq!(
        fails("G21 G90 G93\nG1 X1 F2\nG1 X2\n"),
        (code::E_INVTIME_F, 3)
    );
    // Leaving G93 forgets F.
    assert_eq!(
        fails("G21 G90 G93\nG1 X1 F2\nG94\nG1 X2\n"),
        (code::E_FEED, 4)
    );
    ok("G21 G90 G93\nG1 X1 F2\nG94 F100\nG1 X2\n");
}

#[test]
fn rotary_words_become_joints() {
    let m = Machine {
        start: Joints {
            a: Some(0.0),
            ..Joints::xyz(Vec3::new(0.0, 0.0, 50.0))
        },
        wcs_origin: None,
    };
    let p = run_with(
        "G21 G90 G94\nG0 A90\nG1 X10 A-30.5 F500\nG91 G0 A400\n",
        &Profile::rs274ngc(),
        &m,
    )
    .unwrap();
    let mv = moves(&p);
    match (mv[0], mv[1], mv[2]) {
        (
            EventKind::Rapid { to: t0, .. },
            EventKind::Linear { from, to: t1, .. },
            EventKind::Rapid { to: t2, .. },
        ) => {
            assert_eq!(t0.a, Some(90.0));
            assert_eq!(from.a, Some(90.0));
            assert_eq!(t1.a, Some(-30.5));
            assert_eq!(t1.b, None);
            assert_eq!(t2.a, Some(369.5));
        }
        k => panic!("{k:?}"),
    }
    // Inch mode does not scale degrees.
    let p = run_with("G20 G90\nG0 A10\n", &Profile::rs274ngc(), &m).unwrap();
    match moves(&p)[0] {
        EventKind::Rapid { to, .. } => assert_eq!(to.a, Some(10.0)),
        k => panic!("{k:?}"),
    }
}

/// M0 exit criterion (architecture §12): an A word on a machine without an A axis.
#[test]
fn a_word_on_machine_without_a_is_unsupported_axis_mode() {
    let text = "G21 G17 G90 G94 G54\nG0 Z5\nG0 X10 A90\n";
    for profile in [
        Profile::rs274ngc(),
        Profile::grbl_1_1(),
        Profile::grbl_1_1().lenient(),
        Profile::fluidnc(),
    ] {
        let e = run_with(text, &profile, &machine()).unwrap_err();
        assert_eq!(
            (e.code, e.line, e.column),
            ("unsupported_axis_mode", 3, 8),
            "{}",
            profile.id
        );
    }
}

#[test]
fn uvw_words() {
    assert_eq!(fails("G21 G90\nG0 U1\n"), (code::UNSUPPORTED_AXIS_MODE, 2));
    let p = run_with(
        "G21 G90\nG0 X1 W1\n",
        &Profile::rs274ngc().lenient(),
        &machine(),
    )
    .unwrap();
    assert_eq!(warnings(&p), [code::W_UVW]);
}

#[test]
fn spindle_coolant_tool_dwell_stops() {
    let p = ok("G21\nT3 M6\nS12000 M3\nS9000\nM8\nM7\nG4 P1.5\nM9\nM5\nM1\nM0\nM2\n");
    let kinds: Vec<EventKind> = p
        .events
        .iter()
        .map(|e| e.kind.clone())
        .filter(|k| !matches!(k, EventKind::Mode(_)))
        .collect();
    assert_eq!(
        kinds,
        [
            EventKind::ToolChange { t: 3 },
            EventKind::Spindle {
                rpm: 12000.0,
                dir: SpindleDir::Cw
            },
            EventKind::Spindle {
                rpm: 9000.0,
                dir: SpindleDir::Cw
            },
            EventKind::Coolant {
                flood: true,
                mist: false
            },
            EventKind::Coolant {
                flood: true,
                mist: true
            },
            EventKind::Dwell { seconds: 1.5 },
            EventKind::Coolant {
                flood: false,
                mist: false
            },
            EventKind::Spindle {
                rpm: 0.0,
                dir: SpindleDir::Off
            },
            EventKind::Stop(StopKind::OptionalPause),
            EventKind::Stop(StopKind::Pause),
            EventKind::End(EndKind::M2),
        ]
    );
    assert_eq!(fails("G21\nM6\n"), (code::E_VALUE, 2));
    assert_eq!(fails("G21\nT1.5\n"), (code::E_VALUE, 2));
    assert_eq!(fails("G21\nG4\n"), (code::E_VALUE, 2));
    assert_eq!(fails("G21\nS-1\n"), (code::E_VALUE, 2));
    assert_eq!(
        fails_with("G21\nT1 M6\n", &Profile::grbl_1_1()),
        (code::E_UNSUPPORTED, 2)
    );
}

#[test]
fn messages() {
    let p = ok("G21 (MSG, change to the 3 mm cutter)\n(not a message)\n");
    let msgs: Vec<&EventKind> = p
        .events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| matches!(k, EventKind::Message(_)))
        .collect();
    assert_eq!(
        msgs,
        [&EventKind::Message("change to the 3 mm cutter".to_owned())]
    );
}

// ---- Warnings (gcode.md §6) ----

#[test]
fn every_warning_code() {
    let w = |t: &str, p: &Profile| warnings(&run_with(t, p, &machine()).unwrap());
    let ngc = Profile::rs274ngc();
    assert_eq!(w("G90\nG0 X1\n", &ngc), [code::W_NOUNITS]);
    let mach_like = Profile {
        arc_mode_configurable: true,
        ..Profile::rs274ngc()
    };
    assert_eq!(
        w("G21 G90 F100\nG0 X1\nG2 X-1 I-1\n", &mach_like),
        [code::W_NOARCMODE]
    );
    assert!(w("G21 G90 G91.1 F100\nG0 X1\nG2 X-1 I-1\n", &mach_like).is_empty());
    assert_eq!(w("G21\nG28.1\n", &ngc), [code::W_G28]);
    assert_eq!(w("G21\nG30.1\n", &ngc), [code::W_G28]);
    // G28/G30 motion is W-G28 too (owner decision); the oracle blocks on it.
    assert_eq!(w("G21\nG0 Z5\nG28\n", &ngc), [code::W_G28]);
    assert_eq!(w("G21\nG30\n", &ngc), [code::W_G28]);
    assert_eq!(
        w("G21 G90 F100\nG0 X1 Y0\nG2 X-1 Y0 R1\n", &ngc),
        [code::W_RARC]
    );
    let long = format!("G21 ({})\n", "x".repeat(80));
    assert_eq!(w(&long, &Profile::grbl_1_1()), [code::W_LONGLINE]);
    assert!(w(&long, &ngc).is_empty());
    assert_eq!(w("N123456 G21\n", &ngc), [code::W_NDIGITS]);
    assert_eq!(w("G21\nM30\nG0 X5\n", &ngc), [code::W_AFTEREND]);
    assert_eq!(w("/G21\n", &ngc), [code::W_BLOCKDEL]);
    assert_eq!(w("G21\nM7 M8\n", &ngc), [code::W_M7M8]);
    // G61 is exact path where the profile documents it so (D29); G61.1 and G64 always warn.
    assert!(w("G61\n", &ngc).is_empty());
    assert_eq!(w("G61.1\n", &ngc), [code::W_PATHCTL]);
    assert_eq!(w("G61\n", &Profile::grbl_1_1()), [code::W_PATHCTL]);
    assert_eq!(w("G64 P0.01\n", &ngc), [code::W_PATHCTL]);
    assert_eq!(
        fails_with("G64\n", &Profile::grbl_1_1()).0,
        code::E_UNSUPPORTED
    );
    assert_eq!(w("G21 G90\nG0 V1\n", &ngc.clone().lenient()), [code::W_UVW]);
    assert_eq!(
        w("%Mach\nG21\n", &ngc.clone().lenient()),
        [code::W_PCTCOMMENT]
    );
    assert_eq!(
        w("G21 G90 F100\nG0 X1\nG2 X-1 I-1 K2\n", &Profile::grbl_1_1()),
        [code::W_ARC_OFFPLANE]
    );
}

#[test]
fn content_after_m30_is_ignored_not_lexed() {
    let p = ok("G21\nM30\n(unclosed\n#garbage\n");
    assert_eq!(warnings(&p), [code::W_AFTEREND]);
    assert_eq!(p.warnings[0].line, 3);
}

#[test]
fn bad_arguments_are_errors() {
    let p = Profile {
        arc_tol_mm: f64::NAN,
        ..Profile::rs274ngc()
    };
    assert_eq!(run_with("G21\n", &p, &machine()).unwrap_err().line, 0);
    let m = Machine::three_axis(Vec3::new(f64::INFINITY, 0.0, 0.0));
    assert_eq!(
        run_with("G21\n", &Profile::rs274ngc(), &m)
            .unwrap_err()
            .code,
        code::E_VALUE
    );
}

// ---- Programs ----

const FACING: &str = "\
(PathCraft facing, GRBL 1.1)
G21 G17 G90 G94 G54
G40 G49 G80
M3 S18000
G0 Z10.000
G0 X-3.000 Y-3.000
G0 Z1.000
G1 Z-0.500 F300.0
G1 X53.000 F1200.0
G1 Y2.000
G1 X-3.000
G1 Y7.000
G1 X53.000
G0 Z10.000
M5
M30
";

#[test]
fn grbl_facing_program_round_trip() {
    for profile in [Profile::grbl_1_1(), Profile::rs274ngc()] {
        let p = run_with(FACING, &profile, &machine()).unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let mv = moves(&p);
        assert_eq!(mv.len(), 10);
        let expect = [
            (0.0, 0.0, 10.0),
            (-3.0, -3.0, 10.0),
            (-3.0, -3.0, 1.0),
            (-3.0, -3.0, -0.5),
            (53.0, -3.0, -0.5),
            (53.0, 2.0, -0.5),
            (-3.0, 2.0, -0.5),
            (-3.0, 7.0, -0.5),
            (53.0, 7.0, -0.5),
            (53.0, 7.0, 10.0),
        ];
        let mut prev = Vec3::new(0.0, 0.0, 50.0);
        for (k, &(x, y, z)) in mv.iter().zip(&expect) {
            let (from, to) = match k {
                EventKind::Rapid { from, to } | EventKind::Linear { from, to, .. } => (from, to),
                k => panic!("{k:?}"),
            };
            assert!(close(from.xyz, prev));
            assert!(close(to.xyz, Vec3::new(x, y, z)));
            assert_eq!(to.a, None);
            prev = to.xyz;
        }
        match mv[4] {
            EventKind::Linear { f, .. } => assert_eq!(*f, 1200.0),
            k => panic!("{k:?}"),
        }
        // NIST §3.8 order: G94 (column 13) comes before G17 and G21.
        let first = p.events.first().unwrap();
        assert_eq!((first.line, first.column), (2, 13));
        assert_eq!(
            first.kind,
            EventKind::Mode(Mode::FeedMode(FeedMode::PerMinute))
        );
        assert!(
            p.events
                .iter()
                .any(|e| e.kind == EventKind::Mode(Mode::Units(Units::Mm))
                    && (e.line, e.column) == (2, 1))
        );
        assert!(matches!(
            p.events.last().unwrap().kind,
            EventKind::End(EndKind::M30)
        ));
        assert!(p.events.iter().any(|e| e.kind
            == EventKind::Spindle {
                rpm: 18000.0,
                dir: SpindleDir::Cw
            }));
    }
}

#[test]
fn hostile_bytes_never_panic() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let arcs = "%\nG20 G18 G91 G91.1 G93\nG0 X1 Y2 Z3\nG2 X1 Z1 I0.5 K0.5 F3\nG90 G17 G94 F10\nG3 X0 Y0 R2\nG3 I1 P3 (MSG, hi)\nG64 P0.1\nT2 M6 M3 S100 M7 M8\nG4 P1\nM30\n%\n";
    let rotary = "G21 G90\nG0 A10 B20 C30\nG1 X1 A-5 F100\nG19 G2 Y1 Z1 J1 K0\nG53 G0 Z0\nM2\n";
    let samples = [FACING, arcs, rotary];
    let m = Machine {
        start: Joints {
            a: Some(0.0),
            b: Some(0.0),
            c: Some(0.0),
            ..Joints::xyz(Vec3::ZERO)
        },
        wcs_origin: Some(Vec3::new(1.0, 2.0, 3.0)),
    };
    let profiles = [
        Profile::rs274ngc(),
        Profile::grbl_1_1().lenient(),
        Profile::fluidnc(),
        Profile::fluidnc().lenient().laser_mode(),
        Profile::smoothieware(),
        Profile::makera().lenient(),
        Profile {
            arc_mode_configurable: true,
            ..Profile::rs274ngc().lenient()
        },
    ];
    let lim = Limits::default();
    let try_all = |b: &[u8]| {
        for p in &profiles {
            let _ = read(b, p, &m, &lim);
            let _ = read(b, p, &machine(), &lim);
            let _ = lex(b, p, &lim);
        }
    };
    for base in samples {
        let base = base.as_bytes();
        for cut in 0..base.len() {
            try_all(&base[..cut]);
        }
        for _ in 0..2000 {
            let mut b = base.to_vec();
            for _ in 0..1 + rnd() % 4 {
                let i = (rnd() % b.len() as u64) as usize;
                b[i] = if rnd() % 2 == 0 {
                    rnd() as u8
                } else {
                    b"GMXYZIJKRPFSTABCN0123456789.-+ ()%;/\n"[(rnd() % 37) as usize]
                };
            }
            try_all(&b);
        }
    }
    for len in 0..300 {
        let b: Vec<u8> = (0..len).map(|_| rnd() as u8).collect();
        try_all(&b);
    }
    // Extremes: huge numbers in incremental mode, deep lines.
    try_all(format!("G21 G91\n{}", "G0 X999999999\n".repeat(2000)).as_bytes());
    try_all(&[b'('; 10_000]);
    try_all(&[b'\r'; 10_000]);
}

#[test]
fn reference_moves_lose_the_position() {
    let p = ok("G21 G90\nG0 X1 Y2 Z5\nG28 Z10\nM30\n");
    let kinds: Vec<&EventKind> = p.events.iter().map(|e| &e.kind).collect();
    // The intermediate point is a known rapid; the stored position is not.
    let i = kinds
        .iter()
        .position(|k| matches!(k, EventKind::ReferenceMove { slot: 28 }))
        .unwrap();
    assert!(
        matches!(kinds[i - 1], EventKind::Rapid { to, .. } if to.xyz == Vec3::new(1.0, 2.0, 10.0))
    );
    assert_eq!(warnings(&p), [code::W_G28]);
    // Any motion after it starts from an unknown position.
    assert_eq!(fails("G21 G90\nG28\nG0 X1\n"), (code::E_REFPOS, 3));
    assert_eq!(fails("G21 G90\nG30\nG30\n"), (code::E_REFPOS, 3));
}

/// The text cut after its first `n` lines, terminators included (as the oracle cuts it).
fn first_lines(text: &[u8], n: usize) -> &[u8] {
    let mut pos = 0;
    for _ in 0..n {
        let rest = &text[pos..];
        if rest.is_empty() {
            break;
        }
        let end = rest
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(rest.len());
        let mut next = (end + 1).min(rest.len());
        if rest.get(end) == Some(&b'\r') && rest.get(end + 1) == Some(&b'\n') {
            next += 1;
        }
        pos += next;
    }
    &text[..pos]
}

#[test]
fn reader_after_n_lines_is_read_of_the_first_n_lines() {
    let texts = [
        "G21 G90 G17\nG0 X1 Y2\nG1 Z-1 F100\nM30\nG0 X9\n",
        "%\nG21 G90 G17\n\nG0 X1\r\nG1 Y1 F200\r%\n\nG0 X5\n",
        "%\nG21 G90 G17\nG0 X1\n",
        "G21 G90 G17\nG0 X1\nG1 X2 Q?\nG0 X3\n",
        "G21 G90 G17\nG0 X1\n%\nG0 X2\n",
        "\n\n  \nG21 G90 G17 T1 M6\nG2 X10 Y0 I5 J0 F100\n",
        "",
    ];
    let p = Profile::rs274ngc();
    let m = machine();
    let limits = Limits::default();
    for t in texts {
        let text = t.as_bytes();
        let lines = text.iter().filter(|&&c| c == b'\n' || c == b'\r').count() + 2;
        let mut r = Reader::new(text, &p, &m, &limits).unwrap();
        let mut failed = false;
        for n in 0..=lines {
            if n > 0 && !failed {
                failed = r.next_line().is_err();
            }
            let want = read(first_lines(text, n), &p, &m, &limits);
            match &want {
                Ok(w) => {
                    assert!(
                        !failed,
                        "{t:?} after {n} lines: the reader failed, read did not"
                    );
                    assert!(r.check_end().is_ok(), "{t:?} after {n} lines");
                    assert_eq!(r.events(), w.events.as_slice(), "{t:?} after {n} lines");
                }
                Err(_) => assert!(
                    failed || r.check_end().is_err(),
                    "{t:?} after {n} lines: read failed, the reader did not"
                ),
            }
        }
        // Whole: the reader and read agree, warnings included.
        let mut r = Reader::new(text, &p, &m, &limits).unwrap();
        let whole = loop {
            match r.next_line() {
                Ok(Some(_)) => {}
                Ok(None) => break r.finish(),
                Err(e) => break Err(e),
            }
        };
        assert_eq!(whole, read(text, &p, &m, &limits), "{t:?}");
    }
    // An invalid machine fails before the first line, as read does.
    let bad = Machine::three_axis(Vec3::new(f64::NAN, 0.0, 0.0));
    assert!(Reader::new(b"G0 X1\n", &p, &bad, &limits).is_err());
}

/// Issue #230: `W-AFTEREND` marks words the reader did not read; comments and blank lines
/// after the end are nothing to warn about.
#[test]
fn only_words_after_the_end_warn() {
    for quiet in [
        "G21\nM30\n\n  \n",
        "G21\nM30\n(done)\n; bye\n ( a ) ( b ) ; c\n",
        "G21\nM2\n(done)\n",
        "%\nG21\n%\n(after the frame)\n\n",
    ] {
        assert!(warnings(&ok(quiet)).is_empty(), "{quiet:?}");
    }
    for (loud, line) in [
        ("G21\nM30\nG1 X100 Z-50 F3000\n", 3),
        ("G21\nM30\n(note)\n\nG0 X1\n(more)\nG0 X2\n", 5),
        ("G21\nM2\n(note) M3\n", 3),
        ("G21\nM30\n(unclosed\n", 3),
        ("G21\nM30\n/G0 X1\n", 3),
        ("%\nG21\n%\n(c)\nG0 X1\n", 5),
        ("%\nG21\n%\n%\n", 4),
    ] {
        let p = ok(loud);
        assert_eq!(warnings(&p), [code::W_AFTEREND], "{loud:?}");
        assert_eq!(p.warnings[0].line, line, "{loud:?}");
    }
}

/// Issue #231: the default caps bound the reader's largest allocation. 20 million events of
/// 224 bytes were 4.5 GB, an out-of-memory abort on a 100 MB file of short moves. A larger
/// `Event` or a higher cap must not bring that back unnoticed.
#[test]
fn the_default_caps_bound_the_memory_of_the_events() {
    let lim = Limits::default();
    let bytes = std::mem::size_of::<Event>()
        .checked_mul(lim.max_events)
        .unwrap();
    assert!(
        bytes <= MAX_DEFAULT_EVENT_BYTES,
        "{} events of {} bytes are {bytes} bytes",
        lim.max_events,
        std::mem::size_of::<Event>()
    );
    assert!(lim.max_lines <= lim.max_events.max(DEFAULT_MAX_EVENTS));
}

/// The cap is an error at the line that passes it, with the events before it read: the file of
/// issue #231 (alternating short rapids) in small.
#[test]
fn a_file_of_short_moves_past_the_event_cap_is_an_error_not_an_abort() {
    let lim = Limits {
        max_events: 1000,
        ..Limits::default()
    };
    let mut text = String::from("G21 G90\n");
    for i in 0..2000 {
        text.push_str(if i % 2 == 0 { "G0X1\n" } else { "G0X0\n" });
    }
    let e = read(text.as_bytes(), &Profile::rs274ngc(), &machine(), &lim).unwrap_err();
    // Line 1 gives two events (units, distance mode), so the 1001st event is on line 1000.
    assert_eq!((e.code, e.line), (code::E_LIMIT, 1000));
}

/// Issue #232: a units change while an F is stored is an error, never a silent rescale.
#[test]
fn units_change_with_a_stored_feed_is_an_error() {
    // The profile's default is mm: F100 was read as mm/min, G20 would make it 2540.
    assert_eq!(fails("F100\nG20\nG90\nG1 X1\n"), (code::E_UNITS_MID, 2));
    // The other order: a controller that converts at the F word runs 254 mm/min.
    assert_eq!(fails("G20\nF10\nG21\nG90\nG1 X1\n"), (code::E_UNITS_MID, 3));
    // F on the line of the units change: which of them applies first differs too.
    assert_eq!(fails("G20 G90 F10\nG1 X1\n"), (code::E_UNITS_MID, 1));
    // Lenient profiles do not rescale either.
    let lenient = Profile::rs274ngc().lenient();
    let e = run_with("F100\nG20\nG90\nG1 X1\n", &lenient, &machine()).unwrap_err();
    assert_eq!((e.code, e.line), (code::E_UNITS_MID, 2));
    // Stating the units that already hold changes nothing, with or without an F.
    ok("G21 G90 F100\nG21\nG1 X1\n");
    // F after the units: one meaning.
    let p = ok("G20\nG90 F10\nG1 X1\n");
    match moves(&p)[0] {
        EventKind::Linear { f, .. } => assert!((f - 254.0).abs() < 1e-9),
        k => panic!("{k:?}"),
    }
}

/// `Program::axis_set`: the first motion that sets each linear axis to a programmed place
/// (issue #229). Incremental words set nothing; G53 does.
#[test]
fn axis_set_names_the_first_motion_that_sets_each_axis() {
    let p = ok("G21 G17 G90\nG0 Z5\nG0 X1\nG91\nG0 Y2\nG90\nG1 Y3 F100\nM30\n");
    let at = |i: usize| {
        let k = p.axis_set[i].unwrap();
        p.events[k].line
    };
    assert_eq!((at(0), at(1), at(2)), (3, 7, 2));
    // Nothing set: no motion, or incremental words only.
    assert_eq!(ok("G21 G17 G90\nM30\n").axis_set, [None; 3]);
    assert_eq!(ok("G21 G17 G91\nG0 X1 Y1 Z1\nM30\n").axis_set, [None; 3]);
    // An arc sets the axes of its end point.
    let p = ok("G21 G17 G90 G91.1\nG2 X2 Y0 I1 J0 F100\nM30\n");
    assert!(p.axis_set[0].is_some() && p.axis_set[1].is_some() && p.axis_set[2].is_none());
}

/// `Program::rotary_set`: the first motion that sets each rotary axis to a programmed angle
/// (M6.6, D66); incremental words set nothing.
#[test]
fn rotary_set_names_the_first_motion_that_sets_each_rotary_axis() {
    let mut m = machine();
    m.start.a = Some(0.0);
    let text = "G21 G17 G90\nG0 Z5\nG91\nG0 A10\nG90\nG0 X1\nG0 A0\nM30\n";
    let p = run_with(text, &Profile::rs274ngc(), &m).unwrap();
    let k = p.rotary_set[0].unwrap();
    assert_eq!(p.events[k].line, 7);
    assert_eq!((p.rotary_set[1], p.rotary_set[2]), (None, None));
    assert_eq!(ok("G21 G17 G90\nG0 Z5\nM30\n").rotary_set, [None; 3]);
}

/// Laser mode (M5.11): S is the beam's power, M4 dynamic power, M5 off; the events stay
/// `Spindle` events with `rpm` holding S. M3 (constant power) warns.
#[test]
fn laser_mode_reads_s_as_power_and_warns_on_m3() {
    let p = Profile::grbl_1_1().laser_mode();
    let text = "G21 G90 G17\nM4 S0\nG1 X1 F600 S6000\nG0 X2 S0\nM5\n";
    let prog = run_with(text, &p, &machine()).unwrap();
    assert!(prog.warnings.is_empty(), "{:?}", prog.warnings);
    let beams: Vec<(f64, SpindleDir)> = prog
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Spindle { rpm, dir } => Some((rpm, dir)),
            _ => None,
        })
        .collect();
    assert_eq!(
        beams,
        vec![
            (0.0, SpindleDir::Ccw),
            (6000.0, SpindleDir::Ccw),
            (0.0, SpindleDir::Ccw),
            (0.0, SpindleDir::Off)
        ]
    );
    // M3 warns in laser mode only.
    let m3 = "G21 G90 G17\nM3 S1000\nG1 X1 F600\nM5\n";
    let w = run_with(m3, &p, &machine()).unwrap().warnings;
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].code, code::W_LASERM3);
    assert_eq!(w[0].line, 2);
    assert!(
        run_with(m3, &Profile::grbl_1_1(), &machine())
            .unwrap()
            .warnings
            .is_empty()
    );
}

// ---- FluidNC (M5.22): the profile reads what FluidNC's documentation states, and nothing else.

fn fluidnc_machine() -> Machine {
    Machine {
        wcs_origin: Some(Vec3::new(-100.0, -100.0, -60.0)),
        ..machine()
    }
}

fn fnc(text: &str) -> Program {
    match run_with(text, &Profile::fluidnc(), &fluidnc_machine()) {
        Ok(p) => p,
        Err(e) => panic!("unexpected error {e}\n{text}"),
    }
}

/// The error's code, line and column under the FluidNC profile.
fn fnc_fails(text: &str) -> (&'static str, usize, usize) {
    match run_with(text, &Profile::fluidnc(), &fluidnc_machine()) {
        Ok(_) => panic!("expected an error\n{text}"),
        Err(e) => (e.code, e.line, e.column),
    }
}

fn spindles(p: &Program) -> Vec<(usize, f64, SpindleDir)> {
    p.events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Spindle { rpm, dir } => Some((e.line, rpm, dir)),
            _ => None,
        })
        .collect()
}

fn messages_of(p: &Program) -> Vec<(usize, &str)> {
    p.events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Message(m) => Some((e.line, m.as_str())),
            _ => None,
        })
        .collect()
}

/// A hand-written program of the words FluidNC documents: both comment forms, a message, a
/// tool change, a helix with a P word, inverse-time feed, G53 with G0, mist and flood coolant.
#[test]
fn fluidnc_reads_a_documented_program_without_warnings() {
    let text = "\
; pocket, 6 mm end mill
G21 G17 G90 G94 G54 (modes)
G91.1
T1 M6 (MSG load the 6 mm end mill)
M3 S12000
M7
G53 G0 Z-5 ; top of Z
G0 X10 Y0
G0 Z1
G1 Z0 F300
G2 X10 Y0 Z-2 I-10 J0 P2 F600
G93
G1 X20 F4
G94
G1 X10 F600
G80
M9
M5
M0
M30
";
    let p = fnc(text);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(messages_of(&p), [(4, "load the 6 mm end mill")]);
    assert!(
        p.events
            .iter()
            .any(|e| e.line == 4 && e.kind == EventKind::ToolChange { t: 1 })
    );
    let turns: Vec<u32> = p
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Arc { turns, .. } => Some(turns),
            _ => None,
        })
        .collect();
    // P2: one full turn more than the arc itself.
    assert_eq!(turns, [1]);
    // G53 G0 Z-5 with the WCS origin at machine Z-60: Z55 in the WCS.
    assert!(close(end_of(moves(&p)[0]), Vec3::new(0.0, 0.0, 55.0)));
    assert!(matches!(
        p.events.last().map(|e| &e.kind),
        Some(EventKind::End(EndKind::M30))
    ));
}

/// FluidNC starts in millimetres (FNC-G); a program that relies on it still warns, and its
/// lines are held to the GRBL family's 70 characters.
#[test]
fn fluidnc_defaults() {
    let p = fnc("G90\nG0 X1\n");
    assert_eq!(warnings(&p), [code::W_NOUNITS]);
    assert_eq!(p.warnings[0].line, 2);
    assert!(p.warnings[0].message.contains("mm assumed (fluidnc)"));
    assert!(close(end_of(moves(&p)[0]), Vec3::new(1.0, 0.0, 50.0)));
    let long = format!("G21 ({})\nG0 X1\n", "x".repeat(70));
    let p = fnc(&long);
    assert_eq!(warnings(&p), [code::W_LONGLINE]);
    assert_eq!(p.warnings[0].line, 1);
}

/// The radius tolerance of an arc: 0.002 mm and 0.0002 in, the NIST values (FluidNC documents
/// none). A mismatch just under it reads, one just over it is an error at its line.
#[test]
fn fluidnc_arc_radius_tolerance() {
    let mm = "G21 G17 G90 F100\nG0 X10 Y0 Z0\n";
    fnc(&format!("{mm}G3 X0 Y10.0019 I-10 J0\n"));
    assert_eq!(
        fnc_fails(&format!("{mm}G3 X0 Y10.0021 I-10 J0\n")),
        (code::E_ARC_RADIUS, 3, 1)
    );
    let inch = "G20 G17 G90\nF10\nG0 X1 Y0 Z0\n";
    fnc(&format!("{inch}G3 X0 Y1.00019 I-1 J0\n"));
    assert_eq!(
        fnc_fails(&format!("{inch}G3 X0 Y1.00021 I-1 J0\n")),
        (code::E_ARC_RADIUS, 4, 1)
    );
    // An arc without an in-plane offset, and one FluidNC could not fit (its error 33).
    assert_eq!(
        fnc_fails(&format!("{mm}G3 X0 Y10\n")),
        (code::E_ARC_NOOFFSET, 3, 1)
    );
    assert_eq!(
        fnc_fails(&format!("{mm}G3 X0 Y10 I-3 J0\n")),
        (code::E_ARC_RADIUS, 3, 1)
    );
}

/// Arc centres are incremental only: G91.1 reads, G90.1 is not listed and is an error.
#[test]
fn fluidnc_arc_distance_mode() {
    let p = fnc("G21 G17 G90 G91.1 F100\nG0 X10 Y0 Z0\nG3 X0 Y10 I-10 J0\n");
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(
        fnc_fails("G21 G17 G90\nG90.1\n"),
        (code::E_UNSUPPORTED, 2, 1)
    );
}

/// `(MSG text)` is FluidNC's message form: `MSG` and one more character are stripped, so
/// NIST's `(MSG, text)` is a message too. The other profiles read only the NIST form.
#[test]
fn fluidnc_message_comments() {
    let text = "G21 (MSG first)\n(msg,second) (MSG:third)\n(MSG)\n(MS G no)\n; MSG not in parentheses\n(MSG\u{e9}fourth)\n(MSG )\n";
    let p = fnc(text);
    assert_eq!(
        messages_of(&p),
        [
            (1, "first"),
            (2, "second"),
            (2, "third"),
            (6, "fourth"),
            (7, "")
        ]
    );
    let p = ok(text);
    assert_eq!(messages_of(&p), [(2, "second")]);
    let p = run_with(text, &Profile::grbl_1_1(), &machine()).unwrap();
    assert_eq!(messages_of(&p), [(2, "second")]);
}

/// M6 sets S to 0 on FluidNC (FNC-SP): a spindle left running through a tool change, or
/// restarted without a new S, runs at S0, and the reader says so at the M6 line.
#[test]
fn fluidnc_m6_sets_s_to_zero() {
    let cw = SpindleDir::Cw;
    // The spindle is on at the tool change.
    let p = fnc("G21\nT1 M6\nM3 S12000\nT2 M6\nG4 P1\nS9000\n");
    assert_eq!(
        spindles(&p),
        [(3, 12000.0, cw), (4, 0.0, cw), (6, 9000.0, cw)]
    );
    // Stopped for the change and restarted without an S: S0, not the old 12000.
    let p = fnc("G21\nT1 M6\nM3 S12000\nM5\nT2 M6\nM3\n");
    assert_eq!(
        spindles(&p),
        [(3, 12000.0, cw), (4, 0.0, SpindleDir::Off), (6, 0.0, cw)]
    );
    // An S in the M6 block is zeroed too: its order with M6 is not documented.
    let p = fnc("G21\nT1 M6 M3 S12000\n");
    assert_eq!(spindles(&p), [(2, 0.0, cw)]);
    // The same tool again: zeroed all the same (the reader does not know the tool in the
    // spindle when the program starts).
    let p = fnc("G21\nT1 M6\nM3 S12000\nM6\n");
    assert_eq!(spindles(&p), [(3, 12000.0, cw), (4, 0.0, cw)]);
    // RS274NGC keeps S across M6.
    let p = ok("G21\nT1 M6\nM3 S12000\nM5\nT2 M6\nM3\n");
    assert_eq!(
        spindles(&p),
        [
            (3, 12000.0, cw),
            (4, 0.0, SpindleDir::Off),
            (6, 12000.0, cw)
        ]
    );
    // M6 needs a T, and T is an integer, as everywhere.
    assert_eq!(fnc_fails("G21\nM6\n"), (code::E_VALUE, 2, 1));
    assert_eq!(fnc_fails("G21\nT1.5 M6\n"), (code::E_VALUE, 2, 1));
}

/// G53 needs G0 or G1 in its block under FluidNC; RS274NGC reads the modal motion.
#[test]
fn fluidnc_g53_needs_its_motion_word() {
    let m = fluidnc_machine();
    fnc("G21 G90\nG53 G0 Z-5\nG53 G1 Z-6 F100\n");
    assert_eq!(fnc_fails("G21 G90\nG0 Z40\nG53 Z-5\n"), (code::E_G53, 3, 1));
    assert_eq!(
        fnc_fails("G21 G90\nG1 Z40 F100\nG53 Z-5\n"),
        (code::E_G53, 3, 1)
    );
    let p = run_with("G21 G90\nG0 Z40\nG53 Z-5\n", &Profile::rs274ngc(), &m).unwrap();
    assert!(close(end_of(moves(&p)[1]), Vec3::new(0.0, 0.0, 55.0)));
    // The other G53 rules hold: an arc, G91, no axis words.
    assert_eq!(
        fnc_fails("G21 G90 F100\nG53 G2 X1 I1\n"),
        (code::E_G53, 2, 1)
    );
    assert_eq!(fnc_fails("G21 G91\nG53 G0 Z-1\n"), (code::E_G53, 2, 1));
    assert_eq!(fnc_fails("G21 G90\nG53 G0\n"), (code::E_G53, 2, 1));
}

/// Every code and construct FluidNC has that the reader cannot judge, and every code its
/// documentation does not list, is an error at its line and column: none is skipped.
#[test]
fn fluidnc_rejects_what_the_reader_cannot_judge() {
    let u = code::E_UNSUPPORTED;
    let c = code::E_CONSTRUCT;
    let cases: &[(&str, &str, usize)] = &[
        // Not listed by FluidNC's documentation.
        ("G61", u, 1),
        ("G61.1", u, 1),
        ("G64", u, 1),
        ("G95", u, 1),
        ("G98", u, 1),
        ("G99", u, 1),
        ("M1", u, 1),
        ("M60", u, 1),
        ("G1 X1 F100 G64 P0.01", u, 12),
        // FluidNC's own codes.
        ("M7.1", u, 1),
        ("M8.1", u, 1),
        ("M61 Q2", u, 1),
        ("M62 P0", u, 1),
        ("M63 P0", u, 1),
        ("M64 P0", u, 1),
        ("M65 P0", u, 1),
        ("M66 P0 L0", u, 1),
        ("M67 E0 Q23.76", code::E_WORD, 5),
        ("M70", u, 1),
        ("M72", u, 1),
        ("M73", u, 1),
        ("M56 P0", u, 1),
        ("G38.2 Z-20 F80", u, 1),
        ("G38.6 Z-20 F80", u, 1),
        ("G38.9 Z-20 F80", u, 1),
        // Controller state the reader cannot know.
        ("G43.1 Z0.25", u, 1),
        ("G10 L2 P1 X0", u, 1),
        ("G10 L20 P1 X0", u, 1),
        ("G92 X0 Y0", u, 1),
        ("G92.1", u, 1),
        ("G81 Z-1 R1 F100", u, 1),
        ("G41", code::E_COMP, 1),
        // Parameters, expressions, flow control.
        ("#<x>=5", c, 1),
        ("G0 X#<x>", c, 4),
        ("G0 X#5221", c, 4),
        ("G0 X[1+2]", c, 4),
        ("o100 if [#5399]", c, 1),
        ("o100 endif", c, 1),
        ("D#<_current_tool>", c, 1),
    ];
    for &(line, code, col) in cases {
        let text = format!("G21 G17 G90 G94\nG0 Z5\n{line}\nM30\n");
        assert_eq!(fnc_fails(&text), (code, 3, col), "{line}");
    }
    // `$` commands, macro separators and S clustering (FNC-G, FNC-MAC): not G-code words.
    for line in [
        "$H",
        "$SD/Run=job.nc",
        "$J=G91 X1 F100",
        "G90&G0X0",
        "M4 S10:20:30",
    ] {
        let text = format!("G21 G17 G90 G94\nG0 Z5\n{line}\nM30\n");
        let e = run_with(&text, &Profile::fluidnc(), &fluidnc_machine()).unwrap_err();
        assert_eq!(e.line, 3, "{line}: {e}");
    }
    // G28/G30 and block delete warn (the oracle blocks on them), as on every profile.
    let p = fnc("G21 G90\nG28.1\n/G0 X1\n");
    assert_eq!(warnings(&p), [code::W_G28, code::W_BLOCKDEL]);
    assert_eq!((p.warnings[0].line, p.warnings[1].line), (2, 3));
    // A `%` inside the file ends it (FNC-G): what follows is not read, and says so.
    let p = fnc("%\nG21 G90\nG0 X1\n%\nG0 X2\n");
    assert_eq!(warnings(&p), [code::W_AFTEREND]);
    assert_eq!(p.warnings[0].line, 5);
}

/// FluidNC's laser is a spindle: M3 constant power, M4 dynamic power (FNC-SP), which is what
/// the reader's laser mode reads.
#[test]
fn fluidnc_laser_mode() {
    let p = Profile::fluidnc().laser_mode();
    let prog = run_with("G21 G90 G17\nM4 S0\nG1 X1 F600 S800\nM5\n", &p, &machine()).unwrap();
    assert!(prog.warnings.is_empty(), "{:?}", prog.warnings);
    let w = run_with("G21 G90 G17\nM3 S800\nG1 X1 F600\nM5\n", &p, &machine())
        .unwrap()
        .warnings;
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!((w[0].code, w[0].line), (code::W_LASERM3, 2));
}

// ---- Smoothieware and Makera (M1.19): the profiles read what the documentation states, and
// nothing else.

fn smo(text: &str) -> Program {
    match run_with(text, &Profile::smoothieware(), &machine()) {
        Ok(p) => p,
        Err(e) => panic!("unexpected error {e}\n{text}"),
    }
}

fn mkr(text: &str) -> Program {
    match run_with(text, &Profile::makera(), &machine()) {
        Ok(p) => p,
        Err(e) => panic!("unexpected error {e}\n{text}"),
    }
}

/// The error's code, line and column under `profile`.
fn fails_at(text: &str, profile: &Profile) -> (&'static str, usize, usize) {
    match run_with(text, profile, &machine()) {
        Ok(_) => panic!("expected an error ({})\n{text}", profile.id),
        Err(e) => (e.code, e.line, e.column),
    }
}

/// The first arc of the program: start, end, centre, direction, turns.
fn first_arc(p: &Program) -> (Vec3, Vec3, Vec3, bool, u32) {
    p.events
        .iter()
        .find_map(|e| match e.kind {
            EventKind::Arc {
                from,
                to,
                center,
                ccw,
                turns,
                ..
            } => Some((from.xyz, to.xyz, center, ccw, turns)),
            _ => None,
        })
        .unwrap()
}

fn smoothie_profiles() -> [Profile; 2] {
    [Profile::smoothieware(), Profile::makera()]
}

/// A hand-written program of the words Smoothieware documents: `;` comments, the listed
/// modes, a helix with incremental I and J, an R arc, a dwell, the other WCS. It has no end
/// word, because Smoothieware documents none.
#[test]
fn smoothieware_reads_a_documented_program_without_warnings() {
    let text = "\
; pocket, 6 mm end mill
G21 ; millimetres
G17 G90 G94
G55
M3 S12000
G0 X10 Y0
G0 Z1
G1 Z0 F300
G2 X10 Y0 Z-2 I-10 J0 F600
G3 X0 Y10 R10 F600
G4 P0.5
G91
G1 X1 F600
G90
G0 Z5
M5
M9
";
    let p = smo(text);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(moves(&p).len(), 7);
    let (from, to, center, ccw, turns) = first_arc(&p);
    assert!(close(from, Vec3::new(10.0, 0.0, 0.0)));
    assert!(close(to, Vec3::new(10.0, 0.0, -2.0)));
    // I-10 J0 from the start point (10, 0): the centre is the origin.
    assert!(close(center, Vec3::new(0.0, 0.0, 0.0)));
    assert!(!ccw);
    assert_eq!(turns, 0);
    assert!(
        p.events
            .iter()
            .any(|e| e.line == 11 && e.kind == EventKind::Dwell { seconds: 0.5 })
    );
    assert!(close(
        end_of(moves(&p).last().unwrap()),
        Vec3::new(1.0, 10.0, 5.0)
    ));
    assert!(!p.events.iter().any(|e| matches!(e.kind, EventKind::End(_))));
}

/// A stock Smoothieware file ends without an end word (owner decision D101): such a program
/// passes the end check, line by line and at the end of the text, while M2 and M30 (which
/// deletes a file) stay errors. The `end_required` switch itself still fails a program at its
/// last line, for a profile that sets it.
#[test]
fn a_smoothieware_program_without_an_end_word_passes_the_end_check() {
    let p = Profile::smoothieware();
    assert!(!p.end_required);
    let text = "G21 G17 G90\nG0 X1\nM5\n";
    let prog = smo(text);
    assert!(prog.warnings.is_empty(), "{:?}", prog.warnings);
    assert_eq!(moves(&prog).len(), 1);
    assert!(
        !prog
            .events
            .iter()
            .any(|e| matches!(e.kind, EventKind::End(_)))
    );
    // Trailing blank lines and comments, and an empty text.
    assert!(smo("G21\nG0 X1\n\n; done\n").warnings.is_empty());
    assert!(smo("").events.is_empty());
    // The reader line by line agrees with `read` of the text cut there.
    let m = machine();
    let lim = Limits::default();
    let mut r = Reader::new(text.as_bytes(), &p, &m, &lim).unwrap();
    assert!(r.check_end().is_ok());
    while r.next_line().unwrap().is_some() {
        assert!(r.check_end().is_ok(), "line {}", r.line());
    }
    assert!(r.finish().is_ok());
    // M2 and M30 stay refused.
    for end in ["M2", "M30"] {
        let t = format!("G21 G17 G90\nG0 X1\n{end}\n");
        assert_eq!(fails_at(&t, &p), (code::E_UNSUPPORTED, 3, 1), "{end}");
    }
    // No built-in profile requires an end word.
    for p in [
        Profile::rs274ngc(),
        Profile::grbl_1_1(),
        Profile::fluidnc(),
        Profile::smoothieware(),
        Profile::makera(),
    ] {
        assert!(!p.end_required, "{}", p.id);
        assert!(run_with(text, &p, &machine()).is_ok(), "{}", p.id);
    }
    // The switch, on a profile that sets it: an error at the last line read, also after
    // trailing comments, and at line 0 of an empty text; M30 ends such a program.
    let strict = Profile {
        end_required: true,
        ..Profile::rs274ngc()
    };
    let e = run_with(text, &strict, &machine()).unwrap_err();
    assert_eq!((e.code, e.line, e.column), (code::E_UNSUPPORTED, 3, 1));
    assert!(e.message.contains("without a program end word"), "{e}");
    let e = run_with("G21\nG0 X1\n\n; done\n", &strict, &machine()).unwrap_err();
    assert_eq!((e.code, e.line), (code::E_UNSUPPORTED, 4));
    let e = run_with("", &strict, &machine()).unwrap_err();
    assert_eq!((e.code, e.line), (code::E_UNSUPPORTED, 0));
    let mut r = Reader::new(text.as_bytes(), &strict, &m, &lim).unwrap();
    assert!(r.check_end().is_err());
    while r.next_line().unwrap().is_some() {
        assert_eq!(r.check_end().unwrap_err().line, r.line());
    }
    assert!(r.finish().is_err());
    assert!(run_with("G21\nG0 X1\nM30\n", &strict, &machine()).is_ok());
}

/// The words Makera's page lists: no G94, G54 alone, M7 for the air, M30 at the end.
#[test]
fn makera_reads_a_documented_program_without_warnings() {
    let text = "\
; plate, 3 mm end mill
G21
G17 G90
G54
M3 S10000
M7
G0 X10 Y0
G0 Z1
G1 Z-1 F200
G3 X-10 Y0 I-10 J0 F500
G4 P1
G0 Z5
M9
M5
M30
";
    let p = mkr(text);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert!(p.events.iter().any(|e| e.line == 6
        && e.kind
            == EventKind::Coolant {
                flood: false,
                mist: true
            }));
    let (_, to, center, ccw, _) = first_arc(&p);
    assert!(close(to, Vec3::new(-10.0, 0.0, -1.0)));
    assert!(close(center, Vec3::new(0.0, 0.0, -1.0)));
    assert!(ccw);
    assert!(matches!(
        p.events.last().map(|e| &e.kind),
        Some(EventKind::End(EndKind::M30))
    ));
}

/// Both start in millimetres; a program that relies on it still warns, and its lines are held
/// to 70 characters.
#[test]
fn smoothieware_and_makera_defaults() {
    for profile in smoothie_profiles() {
        let p = run_with("G90\nG0 X1\n", &profile, &machine()).unwrap();
        assert_eq!(warnings(&p), [code::W_NOUNITS]);
        assert_eq!(p.warnings[0].line, 2);
        let want = format!("mm assumed ({})", profile.id);
        assert!(p.warnings[0].message.contains(&want));
        assert!(close(end_of(moves(&p)[0]), Vec3::new(1.0, 0.0, 50.0)));
        let long = format!("G21 ;{}\nG0 X1\n", "x".repeat(70));
        let p = run_with(&long, &profile, &machine()).unwrap();
        assert_eq!(warnings(&p), [code::W_LONGLINE]);
        assert_eq!(p.warnings[0].line, 1);
    }
}

/// M30 is the program end on Makera ("no action") and deletes a file on stock Smoothieware:
/// the one reads it, the other names what it does. M2 and M0 are listed by neither.
#[test]
fn m30_ends_a_makera_program_and_is_an_error_on_smoothieware() {
    let text = "G21 G90\nG0 X1\nM30\n";
    let p = mkr(text);
    assert!(matches!(
        p.events.last().map(|e| (&e.kind, e.line)),
        Some((EventKind::End(EndKind::M30), 3))
    ));
    let e = run_with(text, &Profile::smoothieware(), &machine()).unwrap_err();
    assert_eq!((e.code, e.line, e.column), (code::E_UNSUPPORTED, 3, 1));
    assert!(e.message.contains("deletes a file"), "{e}");
    for profile in smoothie_profiles() {
        for end in ["M2", "M0", "M1", "M60"] {
            let text = format!("G21 G90\nG0 X1\n{end}\n");
            assert_eq!(
                fails_at(&text, &profile),
                (code::E_UNSUPPORTED, 3, 1),
                "{end} ({})",
                profile.id
            );
        }
    }
}

/// Every code the documentation does not list, or lists with a meaning the reader cannot
/// judge, is an error at its word.
#[test]
fn smoothieware_and_makera_reject_what_is_not_documented() {
    let u = code::E_UNSUPPORTED;
    let both: &[(&str, &str, usize)] = &[
        // Not listed by either page.
        ("G40", u, 1),
        ("G49", u, 1),
        ("G80", u, 1),
        ("G90.1", u, 1),
        ("G91.1", u, 1),
        ("G17 G90 G91.1", u, 9),
        ("G93", u, 1),
        ("G95", u, 1),
        ("G61", u, 1),
        ("G61.1", u, 1),
        ("G64", u, 1),
        ("G98", u, 1),
        ("G99", u, 1),
        ("M4 S1000", u, 1),
        ("M8", u, 1),
        // G30 probes on Smoothieware and is not listed by Makera.
        ("G30", u, 1),
        ("G30.1", u, 1),
        ("G30 Z-10 F100", u, 1),
        // G53 acts on the G0/G1 that follows, on this line or the next.
        ("G53", u, 1),
        ("G53 G0 Z0", u, 1),
        // T is not a tool preselect, and M6 is not documented for these machines.
        ("T1", u, 1),
        ("T1 M6", u, 4),
        ("M6", u, 1),
        // Codes of the controller the reader does not know.
        ("G10 L2 P1 X0", u, 1),
        ("G92 X0 Y0", u, 1),
        ("G92.1", u, 1),
        ("G92.4 X0", u, 1),
        ("G43.2 Z0.05", u, 1),
        ("G38.2 Z-10", u, 1),
        ("G32 R1 X0 Y0 A10 B10 H2", u, 1),
        ("G28.2", u, 1),
        ("G29", u, 1),
        ("M17", u, 1),
        ("M24", u, 1),
        ("M220 S50", u, 1),
        ("M321", u, 1),
        ("M370", u, 1),
        ("M490.1", u, 1),
        ("M491", u, 1),
        ("M600", u, 1),
        ("M801 S100", u, 1),
        ("M999", u, 1),
        ("G41", code::E_COMP, 1),
        // P turns on an arc are not documented.
        ("G2 X0 Y0 I-5 J0 P2 F100", code::E_ARC_P, 17),
        // Console commands and what is not a G-code word.
        ("$H", code::E_WORD, 1),
        ("version", code::E_WORD, 1),
        ("G0 X[1+2]", code::E_CONSTRUCT, 4),
        ("G0 X1*71", code::E_CONSTRUCT, 6),
    ];
    for profile in smoothie_profiles() {
        for &(line, code, col) in both {
            let text = format!("G21 G17 G90\nG0 X5 Y0\n{line}\n");
            assert_eq!(
                fails_at(&text, &profile),
                (code, 3, col),
                "{line} ({})",
                profile.id
            );
        }
    }
    // Listed by Smoothieware, not by Makera.
    for line in [
        "G94", "G55", "G56", "G57", "G58", "G59", "G59.1", "G59.2", "G59.3",
    ] {
        let text = format!("G21 G17 G90\n{line}\nG0 X5\n");
        assert!(smo(&text).warnings.is_empty(), "{line}");
        assert_eq!(fails_at(&text, &Profile::makera()), (u, 2, 1), "{line}");
    }
    let text = "G21 G90\nG28.1\n";
    assert_eq!(warnings(&smo(text)), [code::W_G28]);
    assert_eq!(fails_at(text, &Profile::makera()), (u, 2, 1));
    // Listed by Makera, not by Smoothieware.
    let text = "G21 G90\nM7\n";
    assert!(mkr(text).warnings.is_empty());
    assert_eq!(fails_at(text, &Profile::smoothieware()), (u, 2, 1));
    // G28 parks, homes or goes to a clearance position: the warning the oracle blocks on.
    for profile in smoothie_profiles() {
        let p = run_with("G21 G90\nG28\n", &profile, &machine()).unwrap();
        assert_eq!(warnings(&p), [code::W_G28], "{}", profile.id);
        assert_eq!(p.warnings[0].line, 2);
        let p = run_with("G21 G90\n/G0 X1\n", &profile, &machine()).unwrap();
        assert_eq!(warnings(&p), [code::W_BLOCKDEL], "{}", profile.id);
    }
}

/// `;` is the documented comment. A parenthesis is an error wherever it stands, and after the
/// program end a `( … )` counts as words, because the controller may run what is inside.
#[test]
fn smoothieware_and_makera_comments() {
    for profile in smoothie_profiles() {
        let p = run_with(
            "; first\nG21 G90 ; units (and a parenthesis in the comment)\nG0 X1;x\n",
            &profile,
            &machine(),
        )
        .unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert_eq!(moves(&p).len(), 1);
        // `;MSG,` is no message here: the documentation has none.
        let p = run_with("G21 ;MSG, hello\n", &profile, &machine()).unwrap();
        assert!(messages_of(&p).is_empty());
        for (text, line, col) in [
            ("(header)\nG21\n", 1, 1),
            ("G21\nG0 X1 (rapid)\n", 2, 7),
            ("G21\n(MSG, load the tool)\n", 2, 1),
            ("G21\n(G0 Z-50)\n", 2, 1),
            ("G21\nG0 X1 )\n", 2, 7),
            ("G21\nG0 (unclosed\n", 2, 4),
        ] {
            assert_eq!(
                fails_at(text, &profile),
                (code::E_PAREN, line, col),
                "{text:?} ({})",
                profile.id
            );
        }
    }
    // After Makera's M30: a `;` comment says nothing, a parenthesis is unread text.
    let p = mkr("G21 G90\nG0 X1\nM30\n; done\n\n");
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let p = mkr("G21 G90\nG0 X1\nM30\n(G0 Z-50)\n");
    assert_eq!(warnings(&p), [code::W_AFTEREND]);
    assert_eq!(p.warnings[0].line, 4);
    // The same line says nothing on a profile that reads the comment.
    let p = run_with(
        "G21 G90\nG0 X1\nM30\n(G0 Z-50)\n",
        &Profile::grbl_1_1(),
        &machine(),
    )
    .unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}

/// Lowercase is for console commands, and N numbers and `%` are not documented.
#[test]
fn smoothieware_and_makera_line_forms() {
    for profile in smoothie_profiles() {
        for (text, code, line, col) in [
            ("G21\ng0 X1\n", code::E_WORD, 2, 1),
            ("G21\nG0 x1\n", code::E_WORD, 2, 4),
            ("G21\nN10 G0 X1\n", code::E_UNSUPPORTED, 2, 1),
            ("G21\nn10 G0 X1\n", code::E_UNSUPPORTED, 2, 1),
            ("%\nG21\n%\n", code::E_PERCENT, 1, 1),
            ("G21\nG0 X1\n%\n", code::E_PERCENT, 3, 1),
            ("% header\nG21\n", code::E_PERCENT, 1, 1),
        ] {
            assert_eq!(
                fails_at(text, &profile),
                (code, line, col),
                "{text:?} ({})",
                profile.id
            );
            // Not a matter of strict reading: the lenient profile refuses them too.
            let e = run_with(text, &profile.clone().lenient(), &machine()).unwrap_err();
            assert_eq!((e.code, e.line), (code, line), "{text:?} lenient");
        }
        // Lowercase inside a `;` comment is text.
        let p = run_with("G21 ; units\n", &profile, &machine()).unwrap();
        assert!(p.warnings.is_empty());
    }
}

/// G2 and G3 are not modal, and a line under a modal G0/G1 needs a leading space: every
/// motion block carries its motion word.
#[test]
fn smoothieware_and_makera_need_a_motion_word_in_every_motion_block() {
    for profile in smoothie_profiles() {
        for (text, col) in [
            ("G21 G90\nG0 X1\nX2\n", 1),
            ("G21 G90\nG0 X1\n X2\n", 2),
            ("G21 G90\nG1 X1 F100\nY2\n", 1),
            ("G21 G90\nG2 X2 Y0 I1 J0 F100\nX0 Y0 I-1 J0\n", 1),
            ("G21 G90\nG2 X2 Y0 I1 J0 F100\nI1 J0\n", 1),
            ("G21 G90\nG0 X1\nG17 Z2\n", 5),
        ] {
            assert_eq!(
                fails_at(text, &profile),
                (code::E_UNSUPPORTED, 3, col),
                "{text:?} ({})",
                profile.id
            );
        }
        let p = run_with(
            "G21 G90\nG0 X1\nG0 X2\nG1 Y2 F100\nG1 Y3 F100\nG2 X4 Y3 I1 J0 F100\nG2 X2 Y3 I-1 J0 F100\n",
            &profile,
            &machine(),
        )
        .unwrap();
        assert_eq!(moves(&p).len(), 6);
    }
    // The other profiles read modal motion as before.
    for profile in [Profile::rs274ngc(), Profile::grbl_1_1(), Profile::fluidnc()] {
        let p = run_with("G21 G90\nG0 X1\nX2\n", &profile, &machine()).unwrap();
        assert_eq!(moves(&p).len(), 2, "{}", profile.id);
    }
}

/// F on G0 "is remembered by subsequent commands": whether a G1 then runs at it is not
/// documented, so F stands only where both readings agree, in a G1/G2/G3 block.
#[test]
fn smoothieware_and_makera_read_f_only_in_feed_blocks() {
    for profile in smoothie_profiles() {
        for (text, line, col) in [
            ("G21 G90\nG0 X1 F3000\nG1 X2\n", 2, 7),
            ("G21 G90\nF300\nG1 X2\n", 2, 1),
            ("G21 G90 F300\nG1 X2\n", 1, 9),
            ("G21 G90\nM3 S1000 F300\n", 2, 10),
        ] {
            assert_eq!(
                fails_at(text, &profile),
                (code::E_UNSUPPORTED, line, col),
                "{text:?} ({})",
                profile.id
            );
        }
        // A feed move before any F is an error as on every profile.
        assert_eq!(
            fails_at("G21 G90\nG0 X1\nG1 X2\n", &profile),
            (code::E_FEED, 3, 1)
        );
        // F of a G1 block holds for the feed moves after it, across a G0.
        let p = run_with(
            "G21 G90\nG1 X1 F300\nG0 X0\nG1 X2\nG3 X0 Y0 I-1 J0\n",
            &profile,
            &machine(),
        )
        .unwrap();
        let feeds: Vec<f64> = p
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Linear { f, .. } | EventKind::Arc { f, .. } => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(feeds, [300.0, 300.0, 300.0], "{}", profile.id);
    }
    // The other profiles read F in any block as before.
    for profile in [Profile::rs274ngc(), Profile::grbl_1_1(), Profile::fluidnc()] {
        let p = run_with("G21 G90\nF300\nG0 X1 F200\nG1 X2\n", &profile, &machine()).unwrap();
        assert!(
            matches!(moves(&p)[1], EventKind::Linear { f, .. } if *f == 200.0),
            "{}",
            profile.id
        );
    }
}

/// Arcs: I and J from the start point with no word for it; the radius tolerance is the NIST
/// value (0.002 mm, 0.0002 in), and an arc just past it is an error. Smoothieware V1 reads
/// the R word, Makera's page does not have it.
#[test]
fn smoothieware_and_makera_arcs() {
    for profile in smoothie_profiles() {
        assert_eq!(profile.arc_tol_mm, 0.002);
        assert_eq!(profile.arc_tol_inch, 0.0002);
        let arc = |y: &str| format!("G21 G17 G90\nG0 X10 Y0\nG3 X0 Y{y} I-10 J0 F600\n");
        let p = run_with(&arc("10.0019"), &profile, &machine()).unwrap();
        assert!(p.warnings.is_empty());
        let e = run_with(&arc("10.0021"), &profile, &machine()).unwrap_err();
        assert_eq!((e.code, e.line), (code::E_ARC_RADIUS, 3), "{}", profile.id);
        let arc = |y: &str| format!("G20 G17 G90\nG0 X1 Y0\nG3 X0 Y{y} I-1 J0 F20\n");
        assert!(run_with(&arc("1.00019"), &profile, &machine()).is_ok());
        let e = run_with(&arc("1.00021"), &profile, &machine()).unwrap_err();
        assert_eq!((e.code, e.line), (code::E_ARC_RADIUS, 3), "{}", profile.id);
        // No arc without an in-plane offset, and arcs in the other planes read.
        assert_eq!(
            fails_at("G21 G90\nG0 X10 Y0\nG3 X0 Y10 F600\n", &profile),
            (code::E_ARC_NOOFFSET, 3, 1)
        );
        let p = run_with(
            "G21 G18 G90\nG0 X10 Z50\nG2 X0 Z40 I-10 K0 F600\n",
            &profile,
            &machine(),
        )
        .unwrap();
        assert_eq!(moves(&p).len(), 2);
    }
    let r = "G21 G17 G90\nG0 X10 Y0\nG3 X0 Y10 R10 F600\n";
    let p = smo(r);
    let (_, _, center, ..) = first_arc(&p);
    assert!((center - Vec3::new(0.0, 0.0, 50.0)).length() < 1e-9);
    assert_eq!(fails_at(r, &Profile::makera()), (code::E_ARC_R, 3, 11));
}

/// The profile of a dialect id, and the reading of the older profiles, which the new flags
/// leave as it was.
#[test]
fn profiles_by_dialect_id() {
    for (id, want) in [
        ("grbl-1.1", Profile::grbl_1_1()),
        ("linuxcnc", Profile::rs274ngc()),
        ("rs274ngc", Profile::rs274ngc()),
        ("fluidnc", Profile::fluidnc()),
        ("smoothieware", Profile::smoothieware()),
        ("makera", Profile::makera()),
    ] {
        assert_eq!(Profile::for_dialect(id), Some(want), "{id}");
    }
    for id in ["", "grbl", "Makera", "smoothie", "marlin", "makera "] {
        assert_eq!(Profile::for_dialect(id), None, "{id:?}");
    }
    for id in ["smoothieware", "makera"] {
        assert_eq!(Profile::for_dialect(id).unwrap().id, id);
    }
    for p in [Profile::rs274ngc(), Profile::grbl_1_1(), Profile::fluidnc()] {
        assert!(
            p.paren_comments
                && p.lowercase
                && p.line_numbers
                && p.percent
                && p.modal_motion
                && p.f_any_block
                && p.t_word
                && p.arc_r
                && p.g_refused.is_empty()
                && p.m_refused.is_empty(),
            "{}",
            p.id
        );
    }
    // Every refused code is one the reader knows: a typo in a table would take nothing away.
    for p in smoothie_profiles() {
        for &(t, why) in p.g_refused {
            let text = format!("G21\nG{}.{}\n", t / 10, t % 10);
            let e = run_with(&text, &p, &machine()).unwrap_err();
            assert_eq!((e.code, e.line), (code::E_UNSUPPORTED, 2), "{text}");
            assert!(e.message.contains(why) && e.message.contains(p.id), "{e}");
        }
        for &(t, why) in p.m_refused {
            let text = format!("G21\nM{}\n", t / 10);
            let e = run_with(&text, &p, &machine()).unwrap_err();
            assert_eq!((e.code, e.line), (code::E_UNSUPPORTED, 2), "{text}");
            assert!(e.message.contains(why) && e.message.contains(p.id), "{e}");
        }
    }
}

/// Issue #12, owner decision: `G43 H<n>` is read on RS274NGC when the machine has a tool table
/// and n is the loaded tool; every other H, and G43 without a tool table, is refused.
#[test]
fn g43_with_the_loaded_tool_and_a_tool_table() {
    let tt = Profile::rs274ngc().with_tool_table(true);
    let pre = "G21 G17 G90\nT1 M6\n";
    let p = run_with(&format!("{pre}G43 H1\nG0 Z5\nG49\nM2\n"), &tt, &machine()).unwrap();
    let modes: Vec<_> = p
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Mode(m @ (Mode::ToolLengthOffset { .. } | Mode::ToolLengthOffsetOff)) => {
                Some((*m, e.line))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        modes,
        [
            (Mode::ToolLengthOffset { h: 1 }, 3),
            (Mode::ToolLengthOffsetOff, 5)
        ]
    );
    assert!(p.warnings.is_empty());
    // The same line as the tool change (M6 runs before G43), and a change of tool that states
    // the new H or G49 on its own line.
    run_with("G21\nT2 M6 G43 H2\nG0 Z5\n", &tt, &machine()).unwrap();
    run_with(
        &format!("{pre}G43 H1\nT2 M6 G43 H2\nT3 M6 G49\nG0 Z5\n"),
        &tt,
        &machine(),
    )
    .unwrap();
    // A selected but not loaded tool is not the loaded one.
    run_with(&format!("{pre}T2\nG43 H1\nG0 Z5\n"), &tt, &machine()).unwrap();
}

/// Every G43 the reader does not read stays refused, with a message saying why.
#[test]
fn g43_refusals() {
    let tt = Profile::rs274ngc().with_tool_table(true);
    let pre = "G21 G17 G90\nT1 M6\n";
    let refused = |text: &str, p: &Profile| {
        let e = match run_with(text, p, &machine()) {
            Ok(prog) => panic!("expected an error, got {:?}\n{text}", prog.events),
            Err(e) => e,
        };
        (e.code, e.line, e.message)
    };
    let cases: &[(&str, &str, usize, &str)] = &[
        // Another tool's H.
        (
            "G43 H2\n",
            code::E_UNSUPPORTED,
            3,
            "H2 is not the loaded tool (T1)",
        ),
        // H0: its meaning depends on the tool changer.
        ("G43 H0\n", code::E_UNSUPPORTED, 3, "H0's meaning"),
        // No H.
        ("G43\n", code::E_UNSUPPORTED, 3, "without H"),
        // H not an integer, negative.
        ("G43 H1.5\n", code::E_VALUE, 3, "H must be"),
        ("G43 H-1\n", code::E_VALUE, 3, "H must be"),
        // A tool change under the offset without a new G43 or G49 on its line.
        (
            "G43 H1\nT2 M6\n",
            code::E_UNSUPPORTED,
            4,
            "M6 loads tool 2 while G43 H1",
        ),
        // H without G43.
        ("G0 X1 H1\n", code::E_WORD, 3, "H word has no effect"),
    ];
    for &(tail, c, line, msg) in cases {
        let (code, l, m) = refused(&format!("{pre}{tail}"), &tt);
        assert_eq!((code, l), (c, line), "{tail}");
        assert!(m.contains(msg), "{tail}: {m}");
    }
    // Before any M6 the tool in the spindle is unknown (a T alone does not load it).
    let (c, _, m) = refused("G21\nT1\nG43 H1\n", &tt);
    assert_eq!(c, code::E_UNSUPPORTED);
    assert!(m.contains("before any M6"), "{m}");
    // Without a tool table, the loaded tool's H is refused too.
    let (c, l, m) = refused(&format!("{pre}G43 H1\n"), &Profile::rs274ngc());
    assert_eq!((c, l), (code::E_UNSUPPORTED, 3));
    assert!(m.contains("no tool table"), "{m}");
    // Other profiles refuse G43 even with a tool table (no G43 there, or not verified).
    for p in [
        Profile::grbl_1_1(),
        Profile::fluidnc(),
        Profile::smoothieware(),
        Profile::makera(),
    ] {
        let p = p.with_tool_table(true);
        assert_eq!(
            fails_with("G21\nG43 H1\n", &p),
            (code::E_UNSUPPORTED, 2),
            "{}",
            p.id
        );
    }
    // G43.1 and G43.2 stay refused with a tool table.
    for g in ["G43.1 Z1", "G43.2 H1"] {
        assert_eq!(
            fails_with(&format!("{pre}{g}\n"), &tt),
            (code::E_UNSUPPORTED, 3),
            "{g}"
        );
    }
}

/// G94 feed moves with rotary motion are timed only where the documentation says which
/// distance F is for (LinuxCNC, gcode.md §2 item 15; M7.6).
#[test]
fn rotary_feed_per_minute_is_documented_on_rs274ngc_only() {
    assert!(Profile::rs274ngc().rotary_feed_per_minute);
    for p in [
        Profile::grbl_1_1(),
        Profile::fluidnc(),
        Profile::smoothieware(),
        Profile::makera(),
    ] {
        assert!(!p.rotary_feed_per_minute, "{}", p.id);
    }
    assert!(Profile::for_dialect("linuxcnc").is_some_and(|p| p.rotary_feed_per_minute));
}
