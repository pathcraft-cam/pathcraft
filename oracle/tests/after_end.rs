//! Words after the program end are a `block` finding (issue #230, oracle.md §2 step 1): the
//! reader stops at M2/M30 and at the closing `%`, so what follows is not verified.

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

fn plate() -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp
}

fn with_tail(tail: &[&str]) -> Vec<String> {
    let mut l = program(&["G0 X5 Y5".to_owned()]);
    l.extend(tail.iter().map(|s| s.to_string()));
    l
}

#[test]
fn a_plunge_after_m30_fails_the_program_at_its_line() {
    let l = with_tail(&["G1 X100 Z-50 F3000"]);
    let r = verify(&text(&l), &plate());
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::UNSUPPORTED_CONSTRUCT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "G1 X100 Z-50 F3000"));
    assert_eq!(f[0].detail.as_deref(), Some("W-AFTEREND"));
}

#[test]
fn comments_and_blank_lines_after_m30_pass_without_a_warning() {
    let l = with_tail(&["", "(end of the program)", "; made by hand", "  "]);
    let r = verify(&text(&l), &plate());
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::GCODE_WARNING), 0);
    assert_eq!(r.count(code::UNSUPPORTED_CONSTRUCT), 0);
}

#[test]
fn words_after_the_closing_percent_fail_the_program() {
    let mut l = vec!["%".to_owned()];
    l.extend(program(&["G0 X5 Y5".to_owned()]));
    l.push("%".to_owned());
    let framed = l.clone();
    assert!(verify(&text(&framed), &plate()).pass);
    l.push("G0 Z-20".to_owned());
    let r = verify(&text(&l), &plate());
    assert!(!r.pass);
    let f = r.with_code(code::UNSUPPORTED_CONSTRUCT).next().unwrap();
    assert_eq!((f.line, f.detail.as_deref()), (l.len(), Some("W-AFTEREND")));
}
