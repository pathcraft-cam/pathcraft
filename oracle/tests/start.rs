//! The start of a file is unknown (issue #229, oracle.md §2 step 2 "Start position"): a move
//! that begins before the program has set X, Y and Z is verified only when it cannot depend on
//! where the machine stands, and is the `block` finding `start_unknown` otherwise.

mod common;
use common::*;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_oracle::verify_sequence;

const HEAD: &[&str] = &["G21", "G17 G90 G91.1 G94", "G40 G80 G49", "G54"];

/// A plate whose top is to be drilled at the WCS origin: the assumed start (0, 0, 5) is right
/// above the hole.
fn plate() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(-10.0, -10.0, -10.0), v(10.0, 10.0, -5.0)),
        v(-10.0, -10.0, -10.0),
        v(10.0, 10.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp
}

fn lines(body: &[&str]) -> Vec<String> {
    HEAD.iter().chain(body).map(|s| s.to_string()).collect()
}

fn starts(r: &pathcraft_oracle::Report) -> Vec<(usize, Option<String>)> {
    r.with_code(code::START_UNKNOWN)
        .map(|f| (f.line, f.detail.clone()))
        .collect()
}

#[test]
fn a_retract_then_xy_at_clearance_then_a_descent_passes() {
    let l = lines(&[
        "G0 Z5",
        "M3 S18000",
        "G0 X0 Y0",
        "G0 Z1",
        "G1 Z-3 F300",
        "G0 Z5",
        "M5",
        "M30",
    ]);
    let r = verify(&text(&l), &plate());
    assert_eq!(r.count(code::START_UNKNOWN), 0, "{:?}", blocks(&r));
    assert!(r.pass, "{:?}", blocks(&r));
}

/// The reproducer of issue #229: with the assumed start above the hole, the combined rapid
/// reads as a move along Z alone.
#[test]
fn a_first_rapid_with_x_y_and_z_below_clearance_is_blocked_at_its_line() {
    let l = lines(&[
        "G0 Z5",
        "M3 S18000",
        "G0 X0 Y0 Z2",
        "G1 Z-3 F300",
        "G0 Z5",
        "M5",
        "M30",
    ]);
    let r = verify(&text(&l), &plate());
    assert!(!r.pass);
    assert_eq!(
        starts(&r),
        vec![(line_of(&l, "G0 X0 Y0 Z2"), Some("unset XY".to_owned()))],
        "{:?}",
        blocks(&r)
    );
    let f = r.with_code(code::START_UNKNOWN).next().unwrap();
    assert_eq!(f.at, Some([0.0, 0.0, 2.0]));
}

#[test]
fn a_descent_before_any_xy_word_is_blocked() {
    // The post leaves out an XY move it believes has no length; the machine is elsewhere.
    let l = lines(&["G0 Z5", "M3 S18000", "G0 Z1", "G1 Z-3 F300", "G0 Z5", "M30"]);
    let r = verify(&text(&l), &plate());
    assert_eq!(
        starts(&r).iter().map(|s| s.0).collect::<Vec<_>>(),
        vec![line_of(&l, "G0 Z1"), line_of(&l, "G1 Z-3 F300")],
        "{:?}",
        blocks(&r)
    );
    // The retract back to the clearance plane is no finding: it cannot depend on XY.
    assert!(!r.pass);
}

#[test]
fn an_xy_move_before_z_is_set_is_blocked() {
    let l = lines(&["M3 S18000", "G0 X5 Y5", "G0 Z5", "M30"]);
    let r = verify(&text(&l), &plate());
    assert_eq!(
        starts(&r),
        vec![(line_of(&l, "G0 X5 Y5"), Some("unset XYZ".to_owned()))]
    );
}

#[test]
fn an_xy_move_below_the_clearance_plane_before_xy_is_set_is_blocked() {
    // Z is set, but to 4.9 mm: below the plane (5 mm).
    let l = lines(&["G0 Z4.9", "G0 X5 Y5", "G0 Z5", "M30"]);
    let r = verify(&text(&l), &plate());
    let at: Vec<usize> = starts(&r).iter().map(|s| s.0).collect();
    assert_eq!(at, vec![line_of(&l, "G0 Z4.9"), line_of(&l, "G0 X5 Y5")]);
}

#[test]
fn incremental_words_set_nothing() {
    // G91 Z-1 from the assumed 5 reads as Z4: the machine's Z is not known, so nothing is.
    let l = lines(&[
        "G0 Z5", "G0 X0", "G91", "G0 Y3", "G90", "G0 Z1", "G0 Z5", "M30",
    ]);
    let r = verify(&text(&l), &plate());
    // Y moved by 3 at the clearance plane (allowed, Y stays unset); the descent is blocked.
    assert_eq!(
        starts(&r),
        vec![(line_of(&l, "G0 Z1"), Some("unset Y".to_owned()))],
        "{:?}",
        blocks(&r)
    );
}

#[test]
fn an_arc_from_an_unset_position_is_blocked() {
    let l = lines(&["G0 Z5", "M3 S18000", "G2 X0 Y0 I2 J0 F500", "M30"]);
    let r = verify(&text(&l), &plate());
    assert_eq!(starts(&r).len(), 1, "{:?}", blocks(&r));
}

/// Every file of a split job starts unknown: the operator changes the tool between them.
#[test]
fn the_second_file_of_a_split_job_starts_unknown_too() {
    let good = lines(&[
        "G0 Z5",
        "M3 S18000",
        "G0 X0 Y0",
        "G0 Z1",
        "G1 Z-3 F300",
        "G0 Z5",
        "M5",
        "M30",
    ]);
    // Where the first file ended, the second descends without setting XY.
    let bad = lines(&["G0 Z5", "M3 S18000", "G0 Z1", "G0 Z5", "M5", "M30"]);
    let file = |name: &str, l: &[String]| ProgramFile {
        name: name.to_owned(),
        text: text(l),
        tool: Some(1),
    };
    let r = verify_sequence(&[file("T1", &good), file("T1b", &bad)], &plate());
    let found: Vec<(usize, usize)> = r
        .with_code(code::START_UNKNOWN)
        .map(|f| (f.file, f.line))
        .collect();
    assert_eq!(found, vec![(1, line_of(&bad, "G0 Z1"))], "{:?}", blocks(&r));
}
