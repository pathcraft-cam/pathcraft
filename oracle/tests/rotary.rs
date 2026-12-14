//! Rotary setups under the oracle (M6.6; oracle.md §2 steps 1b and 3, architecture §12.1):
//! rapids that turn the A axis, subdivided in joint space; the clearance cylinder and its rapid
//! rule (D64); the rotary range in `envelope`; and what stays `unsupported_axis_mode` until the
//! tri-dexel stock (M6.7, M6.8). Hand-written programs with injected faults, each found at its
//! line.
//!
//! The machine is a fourth axis: A turns the part about X through the WCS origin (D63). The
//! stock is a 40 × 20 × 20 mm bar around the axis, the part a smaller bar inside it, and the
//! clearance cylinder has `safe_r` = 20 mm. T1 is the 6 mm flat cutter.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

const SAFE_R: f64 = 20.0;

fn fourth_axis() -> Chain {
    let lin = |name: &str, d: pathcraft_geom::Vec3| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: v(0.0, 0.0, 0.0),
            range: Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0)),
            lin("Y", v(0.0, 1.0, 0.0)),
            lin("Z", v(0.0, 0.0, 1.0)),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

/// The bar on the fourth axis, A limited to `a_range` (degrees; `None` for continuous).
fn bar(a_range: Option<(f64, f64)>) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(5.0, -5.0, -5.0), v(35.0, 5.0, 5.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: a_range.map(|r| r.0),
        max: a_range.map(|r| r.1),
        max_feed: 3600.0,
    });
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: SAFE_R,
    };
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

/// The test program around `body`: modes, the spindle, and the tool at Z30 (beyond the
/// cylinder) before and after.
fn lines(body: &[&str]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A0",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

fn run(body: &[&str], inp: &pathcraft_oracle::VerifyInput) -> (Report, Vec<String>) {
    let l = lines(body);
    (verify(&text(&l), inp), l)
}

/// The one finding of `code` at the line `at` (there may be others elsewhere).
fn found_at(r: &Report, code: &str, l: &[String], at: &str) -> pathcraft_oracle::Finding {
    let line = line_of(l, at);
    let f: Vec<_> = r.with_code(code).filter(|f| f.line == line).collect();
    assert_eq!(f.len(), 1, "{code} at {at}: {:?}", blocks(r));
    f[0].clone()
}

/// The one finding of `code`, at the line `at`.
fn one_at(r: &Report, code: &str, l: &[String], at: &str) -> pathcraft_oracle::Finding {
    let f: Vec<_> = r.with_code(code).collect();
    assert_eq!(f.len(), 1, "{code}: {:?}", blocks(r));
    assert_eq!(f[0].line, line_of(l, at), "{code}: {:?}", f[0]);
    f[0].clone()
}

/// The exit criterion: an index rotation below the clearance cylinder is `rapid_clearance` at
/// its line. At the cylinder's height it passes, and it keeps the height it starts at.
#[test]
fn an_index_rotation_below_the_clearance_cylinder_is_blocked_at_its_line() {
    let inp = bar(None);
    let (ok, _) = run(&["G0 X20 Y0", "G0 Z20", "G0 A90", "G0 A0"], &inp);
    assert!(ok.pass, "{:?}", blocks(&ok));
    let (low, l) = run(&["G0 X20 Y0", "G0 Z15", "G0 A90", "G0 A45"], &inp);
    assert!(!low.pass);
    // Both rotations are below the cylinder; each is found at its line, at its lower end.
    assert_eq!(low.count(code::RAPID_CLEARANCE), 2, "{:?}", blocks(&low));
    for at in ["G0 A90", "G0 A45"] {
        let f = found_at(&low, code::RAPID_CLEARANCE, &l, at);
        assert!((f.value.expect("a value") - 15.0).abs() < 1e-9, "{f:?}");
        assert_eq!(f.limit, Some(SAFE_R));
    }
    // Two whole turns (D66: A720 is two turns) at the cylinder's height.
    let (turns, _) = run(&["G0 X20 Y0", "G0 Z20", "G0 A720", "G0 A0"], &inp);
    assert!(turns.pass, "{:?}", blocks(&turns));
}

/// A rapid that turns A and drops Z is judged at its lower end, since the axes may move in any
/// order (D64).
#[test]
fn a_rotary_rapid_is_judged_at_its_lower_end() {
    let inp = bar(None);
    let (r, l) = run(&["G0 X20 Y0", "G0 Z25", "G0 Z15 A90", "G0 Z30 A0"], &inp);
    // Both are judged at their lower end, Z15, the second at its start.
    for at in ["G0 Z15 A90", "G0 Z30 A0"] {
        let f = found_at(&r, code::RAPID_CLEARANCE, &l, at);
        assert!(
            (f.value.expect("a value") - 15.0).abs() < 1e-9,
            "{at}: {f:?}"
        );
    }
    let (ok, _) = run(&["G0 X20 Y0", "G0 Z25", "G0 Z20 A90", "G0 Z30 A0"], &inp);
    assert!(ok.pass, "{:?}", blocks(&ok));
}

/// A rapid across the part inside the cylinder is blocked; one along the tool axis alone (an
/// approach) is the standoff's, and one beside the bar's end does not cross it.
#[test]
fn a_rapid_across_the_part_inside_the_cylinder_is_blocked() {
    let inp = bar(None);
    let (r, l) = run(&["G0 X20 Y-30", "G0 Z15", "G0 Y30"], &inp);
    let f = one_at(&r, code::RAPID_CLEARANCE, &l, "G0 Y30");
    assert!(f.message.contains("across the part"), "{}", f.message);
    let (approach, _) = run(&["G0 X20 Y0", "G0 Z15"], &inp);
    assert!(approach.pass, "{:?}", blocks(&approach));
    let (beside, _) = run(&["G0 X60 Y-30", "G0 Z15", "G0 Y30"], &inp);
    assert!(beside.pass, "{:?}", blocks(&beside));
}

/// The rotary range in `envelope`: A is a machine value, judged absolutely, whatever the WCS
/// origin (which offsets X, Y and Z only) and without it.
#[test]
fn a_outside_its_range_is_envelope_at_its_line() {
    for origin in [Some(v(0.0, 0.0, 0.0)), Some(v(5.0, 7.0, -3.0)), None] {
        let mut inp = bar(Some((-90.0, 90.0)));
        inp.limits.wcs_origin = origin;
        let (ok, _) = run(&["G0 X20 Y0", "G0 A80", "G0 A0"], &inp);
        assert_eq!(ok.count(code::ENVELOPE), 0, "{origin:?}: {:?}", blocks(&ok));
        let (r, l) = run(&["G0 X20 Y0", "G0 A120", "G0 A0"], &inp);
        let f = one_at(&r, code::ENVELOPE, &l, "G0 A120");
        assert!(f.message.contains("120"), "{origin:?}: {}", f.message);
    }
}

/// What M6.6 does not judge yet is `unsupported_axis_mode` at its line: a feed that turns A
/// (D67), a feed at a turned tool axis (the tri-dexel stock, M6.7), a rotary rapid under a
/// plane clearance, and one beside a machine-frame fixture (M6.8).
#[test]
fn what_m6_6_does_not_judge_is_unsupported_axis_mode_at_its_line() {
    let inp = bar(None);
    let (r, l) = run(&["G0 X20 Y0", "G1 A90 F360"], &inp);
    one_at(&r, code::UNSUPPORTED_AXIS_MODE, &l, "G1 A90 F360");
    let (r, _) = run(&["G0 X20 Y0", "G0 A90", "G1 Z12 F300"], &inp);
    assert!(!r.pass);
    assert!(
        r.count(code::UNSUPPORTED_AXIS_MODE) >= 1,
        "{:?}",
        blocks(&r)
    );
    let mut plane = bar(None);
    plane.expect.clearance = Clearance::Plane { z: 25.0 };
    let (r, l) = run(&["G0 X20 Y0", "G0 A90"], &plane);
    // The reader's state has A at 90 afterwards, so later moves are at a turned tool axis too.
    let at = line_of(&l, "G0 A90");
    assert!(
        r.with_code(code::UNSUPPORTED_AXIS_MODE)
            .any(|f| f.line == at && f.message.contains("plane clearance")),
        "{:?}",
        blocks(&r)
    );
    let mut fixture = bar(None);
    fixture.fixtures.push(KeepOut {
        name: "clamp".into(),
        min: v(-60.0, -60.0, -60.0),
        max: v(-50.0, -50.0, -50.0),
        frame: FixtureFrame::Machine,
    });
    let (r, l) = run(&["G0 X20 Y0", "G0 A90"], &fixture);
    let at = line_of(&l, "G0 A90");
    assert!(
        r.with_code(code::UNSUPPORTED_AXIS_MODE)
            .any(|f| f.line == at && f.message.contains("M6.8")),
        "{:?}",
        blocks(&r)
    );
}

/// The cylinder is checked against the machine and the stock: on a machine without a
/// part-side rotary it is `unsupported_axis_mode`; off the joint's line, or with the stock or a
/// workpiece-frame fixture beyond it, `invalid_input`.
#[test]
fn the_clearance_cylinder_is_checked_against_the_chain_and_the_stock() {
    let mut three = bar(None);
    three.kinematics = xyz_chain();
    three.limits.axes.retain(|a| a.name != 'A');
    let (r, _) = run(&["G0 X20 Y0"], &three);
    assert!(
        r.count(code::UNSUPPORTED_AXIS_MODE) >= 1,
        "{:?}",
        blocks(&r)
    );
    let mut off = bar(None);
    off.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 1.0),
        axis: UnitVec3::X,
        radius: SAFE_R,
    };
    assert_eq!(run(&["G0 X20 Y0"], &off).0.count(code::INVALID_INPUT), 1);
    let mut tilted = bar(None);
    tilted.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::Y,
        radius: SAFE_R,
    };
    assert_eq!(run(&["G0 X20 Y0"], &tilted).0.count(code::INVALID_INPUT), 1);
    let mut small = bar(None);
    small.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 12.0,
    };
    let r = run(&["G0 X20 Y0"], &small).0;
    assert_eq!(r.count(code::INVALID_INPUT), 1, "{:?}", blocks(&r));
    let mut fixture = bar(None);
    fixture.fixtures.push(KeepOut {
        name: "clamp".into(),
        min: v(0.0, 18.0, 0.0),
        max: v(5.0, 22.0, 4.0),
        frame: FixtureFrame::Workpiece,
    });
    assert_eq!(
        run(&["G0 X20 Y0"], &fixture).0.count(code::INVALID_INPUT),
        1
    );
    for radius in [0.0, -1.0, f64::NAN] {
        let mut bad = bar(None);
        bad.expect.clearance = Clearance::Cylinder {
            point: v(0.0, 0.0, 0.0),
            axis: UnitVec3::X,
            radius,
        };
        assert_eq!(
            run(&["G0 X20 Y0"], &bad).0.count(code::INVALID_INPUT),
            1,
            "{radius}"
        );
    }
}

/// The joint-space subdivision's bound is reported when A turns (cell/20), 0 when it does not;
/// a turn that would need more pieces than the cap is `unsupported`, never coarsened.
#[test]
fn the_subdivision_bound_is_reported_and_capped() {
    let inp = bar(None);
    let tol = tolerances();
    let (turn, _) = run(&["G0 X20 Y0", "G0 A90", "G0 A0"], &inp);
    let want = tol.arc_chord_cell_fraction * turn.metrics.cell_mm;
    assert!(
        (turn.metrics.fk_subdivision_mm - want).abs() < 1e-15,
        "{}",
        turn.metrics.fk_subdivision_mm
    );
    let (still, _) = run(&["G0 X20 Y0"], &inp);
    assert_eq!(still.metrics.fk_subdivision_mm, 0.0);
    let (many, l) = run(&["G0 X20 Y0", "G0 A144000"], &inp);
    one_at(&many, code::UNSUPPORTED, &l, "G0 A144000");
}

/// A move of whole turns has its midpoint pose at its ends; the subdivision still splits it
/// into pieces of at most a quarter turn, so its path is bounded like any other.
#[test]
fn whole_turns_are_subdivided() {
    use pathcraft_oracle::fk;
    let chain = fourth_axis();
    let from = [20.0, 0.0, 30.0, 0.0];
    let to = [20.0, 0.0, 30.0, 720.0];
    let pieces = fk::subdivide(&chain, &from, &to, 0.0025).expect("a subdivision");
    assert!(pieces.len() >= 8, "{}", pieces.len());
    // Every piece's chord stays within the bound of the circle the tip runs on (r = 30).
    for p in &pieces {
        let mid = (p.from.p + p.to.p) * 0.5;
        let r = (mid.y * mid.y + mid.z * mid.z).sqrt();
        assert!(30.0 - r < 0.0025, "{r}");
    }
}

/// A rotary joint may stand anywhere when a file starts (D66): before the program's first A
/// word only a move along Z to the cylinder's top or above is verified. A rapid in XY before it
/// is `start_unknown` at its line; Z30, then A0, then XY passes.
#[test]
fn motion_before_the_first_rotary_word_is_start_unknown() {
    let inp = bar(None);
    let l: Vec<String> = [
        "(PathCraft rotary test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 X20 Y0",
        "G0 A0",
        "M3 S18000",
        "G0 Z30",
        "M5",
        "M30",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = verify(&text(&l), &inp);
    found_at(&r, code::START_UNKNOWN, &l, "G0 X20 Y0");
    // The usual order: up to the cylinder, the angle, then XY.
    let (ok, _) = run(&["G0 X20 Y0", "G0 Z20"], &inp);
    assert!(ok.pass, "{:?}", blocks(&ok));
    // The first A word turning with an XY move: the start angle is unknown during it.
    let mut l2 = l.clone();
    l2.retain(|x| x != "G0 X20 Y0" && x != "G0 A0");
    l2.insert(6, "G0 X20 Y0 A90".to_owned());
    let r = verify(&text(&l2), &inp);
    found_at(&r, code::START_UNKNOWN, &l2, "G0 X20 Y0 A90");
}

/// Just past the cylinder's limit (`safe_r − height_noise_mm`, 19.9995 mm here): a rotation or
/// a rapid across the part 0.0001 mm above it passes, and 0.0001 mm below it is
/// `rapid_clearance`. The same margin bounds the start rule (D66): a move up to just above the
/// limit before the first A word passes, one to just below it is `start_unknown`, both for
/// the linear axes and for the rotary angle.
#[test]
fn the_cylinder_limit_holds_just_past_its_margin() {
    let inp = bar(None);
    let (ok, _) = run(&["G0 X20 Y0", "G0 Z19.9996", "G0 A90", "G0 A0"], &inp);
    assert!(ok.pass, "{:?}", blocks(&ok));
    let (low, l) = run(&["G0 X20 Y0", "G0 Z19.9994", "G0 A90"], &inp);
    let f = one_at(&low, code::RAPID_CLEARANCE, &l, "G0 A90");
    assert!((f.value.expect("a value") - 19.9994).abs() < 1e-9, "{f:?}");
    assert_eq!(f.limit, Some(SAFE_R));

    let (ok, _) = run(&["G0 X20 Y-30", "G0 Z19.9996", "G0 Y30"], &inp);
    assert!(ok.pass, "{:?}", blocks(&ok));
    let (low, l) = run(&["G0 X20 Y-30", "G0 Z19.9994", "G0 Y30"], &inp);
    one_at(&low, code::RAPID_CLEARANCE, &l, "G0 Y30");

    let start = |z: &str| -> (Report, Vec<String>) {
        let l: Vec<String> = [
            "(PathCraft rotary test)",
            "G21",
            "G17 G90 G91.1 G94",
            "G40 G80 G49",
            "G54",
            z,
            "G0 A0",
            "G0 X20 Y0",
            "M3 S18000",
            "G0 Z30",
            "M5",
            "M30",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        (verify(&text(&l), &inp), l)
    };
    let (ok, _) = start("G0 Z19.9996");
    assert!(ok.pass, "{:?}", blocks(&ok));
    // Both start rules, the linear axes' and the rotary angle's, use the cylinder's top.
    let (low, l) = start("G0 Z19.9994");
    let line = line_of(&l, "G0 Z19.9994");
    let at: Vec<_> = low
        .with_code(code::START_UNKNOWN)
        .filter(|f| f.line == line)
        .collect();
    assert_eq!(at.len(), 2, "{:?}", blocks(&low));
    assert!(
        at.iter().any(|f| f.message.contains("rotary angle")),
        "{:?}",
        blocks(&low)
    );
}
