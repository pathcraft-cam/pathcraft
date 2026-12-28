//! Laser programs on a rotary setup (M7.8, oracle.md §2b item 6): the beam checks of M5's laser
//! programs on moves with the part turned (a rapid with the beam on, the power range, the beam
//! on at the end), and the geometric laser checks (the head, the fixtures, the burnt track and
//! coverage) refused by name on every such move, never judged with the part's frame ignored.
//!
//! The machine is a fourth axis (A about X through the WCS origin), `safe_r` 20 mm; the stock a
//! Ø20 × 40 mm cylinder about the axis, the part a 40 × 12 × 12 mm bar inside it. The laser: a
//! 0.2 mm spot 5 mm below the head, S1000 full power, the drawing one line along X.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec2;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_laser;
use pathcraft_tool::Laser;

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

fn rod() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -6.0, -6.0), v(40.0, 6.0, 6.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.tools.clear();
    inp.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: None,
        max: None,
        max_feed: 3600.0,
    });
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 20.0,
        unit_body_in_fixtures: true,
    };
    inp.resolution.cell = 0.5;
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

fn laser() -> LaserInput {
    LaserInput {
        head: Laser {
            name: "test diode".to_owned(),
            spot_d: 0.2,
            focus_distance: 5.0,
            power_min: 0.0,
            power_max: 1.0,
        },
        s_full: 1000.0,
        power_min: 0.0,
        power_max: 1.0,
        lines: vec![LaserLine {
            points: vec![Vec2::new(10.0, 0.0), Vec2::new(20.0, 0.0)],
            closed: false,
        }],
        fills: vec![],
    }
}

/// Preamble, the body, the beam off and a retract.
fn program(body: &[&str]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary laser test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G54",
        "G0 Z30",
        "G0 A0",
        "M4 S0",
        "G0 X10 Y0",
        "G0 Z10",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(
        ["G1 S0", "M5", "G0 Z30", "M2"]
            .iter()
            .map(|s| s.to_string()),
    );
    l
}

fn run(l: &[String]) -> Report {
    let files = [ProgramFile {
        name: "laser".to_owned(),
        text: text(l),
        tool: None,
    }];
    verify_laser(&files, &rod(), &laser())
}

fn lines_of(r: &Report, code: &str) -> Vec<usize> {
    let mut v: Vec<usize> = r.with_code(code).map(|f| f.line).collect();
    v.sort_unstable();
    v
}

/// The refusal names what is not judged.
fn refused_by_name(r: &Report) {
    for f in r.with_code(code::UNSUPPORTED_AXIS_MODE) {
        assert!(
            f.message.contains("head") && f.message.contains("track"),
            "{}",
            f.message
        );
    }
}

/// With the part at A0 throughout, only the retract before the first A word and the move that
/// first commands A are refused: until then the joint stands anywhere (D66). Every other move
/// is judged as on a table, the burnt track among them.
#[test]
fn a_program_at_a0_is_refused_only_where_it_sets_the_angle() {
    let l = program(&["G1 X20 S500 F1000"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        vec![line_of(&l, "G0 Z30"), line_of(&l, "G0 A0")],
        "{:?}",
        blocks(&r)
    );
    refused_by_name(&r);
    assert_eq!(r.count(code::BURN_OUTSIDE), 0, "{:?}", blocks(&r));
    let far = program(&["G1 X25 S500 F1000"]);
    assert_eq!(
        lines_of(&run(&far), code::BURN_OUTSIDE),
        vec![line_of(&far, "G1 X25 S500 F1000")]
    );
}

/// A rapid that turns A with the beam on is `beam_on_rapid` at its line, beside the refusal of
/// the geometric checks; with the beam off only the refusal stays.
#[test]
fn a_rotary_rapid_with_the_beam_on_is_found() {
    let l = program(&["G1 X20 S500 F1000", "G0 A90", "G1 S0"]);
    let r = run(&l);
    let at = line_of(&l, "G0 A90");
    assert_eq!(
        lines_of(&r, code::BEAM_ON_RAPID),
        vec![at],
        "{:?}",
        blocks(&r)
    );
    assert!(lines_of(&r, code::UNSUPPORTED_AXIS_MODE).contains(&at));
    refused_by_name(&r);
    let l = program(&["G1 X20 S500 F1000", "G1 S0", "G0 A90"]);
    let r = run(&l);
    assert_eq!(r.count(code::BEAM_ON_RAPID), 0, "{:?}", blocks(&r));
    // The retract before A is set, the move setting A, the rotation, and the retract at A90.
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        vec![
            line_of(&l, "G0 Z30"),
            line_of(&l, "G0 A0"),
            line_of(&l, "G0 A90"),
            l.len() - 1
        ]
    );
}

/// Every move with the part turned is refused by name: the rotation, a burning feed at a fixed
/// A90, a feed that turns A in inverse time and the rapid back, besides the moves up to the one
/// that first commands A; the burning move at A0 after them is judged (on the drawing, so no finding).
#[test]
fn every_move_with_the_part_turned_is_refused_by_name() {
    let l = program(&[
        "G0 A90",
        "G1 X15 S500 F1000",
        "G93 G1 X20 A180 F10",
        "G94 G1 S0",
        "G0 A0 (back)",
        "G1 X15 S500 F1000 (at A0)",
    ]);
    let r = run(&l);
    let want: Vec<usize> = [
        "G0 Z30",
        "G0 A0",
        "G0 A90",
        "G1 X15 S500 F1000",
        "G93 G1 X20 A180 F10",
        "G0 A0 (back)",
    ]
    .iter()
    .map(|s| line_of(&l, s))
    .collect();
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        want,
        "{:?}",
        blocks(&r)
    );
    refused_by_name(&r);
    assert!(!r.pass);
    // No head, fixture or track finding is made up with the part's frame ignored.
    for c in [
        code::HEAD_CONTACT,
        code::FIXTURE_CONTACT,
        code::BURN_OUTSIDE,
    ] {
        assert_eq!(r.count(c), 0, "{c}: {:?}", blocks(&r));
    }
}

/// The power range is judged with the part turned: S1001 at A90 is past full power.
#[test]
fn the_power_range_is_judged_with_the_part_turned() {
    let l = program(&["G0 A90", "G1 X15 S1000 F1000", "G1 X20 S1001"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::POWER_LIMIT),
        vec![line_of(&l, "G1 X20 S1001")],
        "{:?}",
        blocks(&r)
    );
}

/// The beam on at the end is judged after moves with the part turned.
#[test]
fn the_beam_on_at_the_end_is_judged_after_a_rotation() {
    let mut l = program(&["G0 A90", "G1 X15 S500 F1000"]);
    l.retain(|s| s != "G1 S0" && s != "M5" && s != "G0 Z30");
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::BEAM_ON_AT_END),
        vec![line_of(&l, "M2")],
        "{:?}",
        blocks(&r)
    );
}

/// The joint rates of a turning feed in a laser program are timed and held as in M7.6.
#[test]
fn a_turning_feed_is_timed_in_a_laser_program() {
    let l = program(&["G0 A90", "G93 G1 X20 A180 F41", "G94"]);
    let r = run(&l);
    // 90° at F41 is 3690 deg/min, past the 3600 of A.
    assert_eq!(
        lines_of(&r, code::FEED_LIMIT),
        vec![line_of(&l, "G93 G1 X20 A180 F41")],
        "{:?}",
        blocks(&r)
    );
    assert_eq!(r.motion.len(), 1);
}

/// Under a plane clearance a laser program's rotation stays refused as rotary work without
/// the cylinder.
#[test]
fn a_rotation_under_a_plane_clearance_stays_refused() {
    let mut inp = rod();
    inp.expect.clearance = Clearance::Plane { z: 25.0 };
    let l = program(&["G0 A90"]);
    let files = [ProgramFile {
        name: "laser".to_owned(),
        text: text(&l),
        tool: None,
    }];
    let r = verify_laser(&files, &inp, &laser());
    let at = line_of(&l, "G0 A90");
    assert!(
        r.with_code(code::UNSUPPORTED_AXIS_MODE)
            .any(|f| f.line == at && f.message.contains("plane clearance")),
        "{:?}",
        blocks(&r)
    );
}

/// Before the program first commands A the part may stand at any angle (D66): every move there
/// is refused by name, the burning one included, never judged as if A were 0.
#[test]
fn moves_before_the_first_a_word_are_refused() {
    let l: Vec<String> = [
        "(PathCraft rotary laser test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G54",
        "G0 Z30",
        "M4 S0",
        "G0 X10 Y0",
        "G1 X20 S500 F1000",
        "G1 S0",
        "M5",
        "M2",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = run(&l);
    assert!(!r.pass);
    let want: Vec<usize> = ["G0 Z30", "G0 X10 Y0", "G1 X20 S500 F1000"]
        .iter()
        .map(|s| line_of(&l, s))
        .collect();
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        want,
        "{:?}",
        blocks(&r)
    );
    for f in r.with_code(code::UNSUPPORTED_AXIS_MODE) {
        assert!(
            f.message.contains("D66") && f.message.contains("track"),
            "{}",
            f.message
        );
    }
    assert_eq!(r.count(code::BEAM_ON_AT_END), 0);
}

/// A rapid with the beam on before A is commanded is still `beam_on_rapid`, without a point:
/// the part's frame is unknown there.
#[test]
fn a_burning_rapid_before_the_first_a_word_has_no_point() {
    let l: Vec<String> = [
        "(PathCraft rotary laser test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G54",
        "G0 Z30",
        "M4 S500",
        "G0 X10 Y0",
        "S0",
        "M5",
        "M2",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = run(&l);
    let f: Vec<_> = r.with_code(code::BEAM_ON_RAPID).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "G0 X10 Y0"));
    assert_eq!(f[0].at, None);
}

/// A feed that turns A with the beam off raises no beam finding; it is refused by name, and the
/// beam ends off, so there is no `beam_on_at_end`.
#[test]
fn a_turning_feed_with_the_beam_off_raises_no_beam_finding() {
    let l = program(&["G0 A90", "G93 G1 X20 A180 S0 F10", "G94"]);
    let r = run(&l);
    for c in [code::BEAM_ON_RAPID, code::BEAM_ON_AT_END, code::POWER_LIMIT] {
        assert_eq!(r.count(c), 0, "{c}: {:?}", blocks(&r));
    }
    assert!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE).contains(&line_of(&l, "G93 G1 X20 A180 S0 F10"))
    );
    refused_by_name(&r);
}

/// A−0.0 and A360 put the part where A0 does, exactly: after the move that sets or turns to
/// them, the burnt track is judged again (one off the drawing is `burn_outside`).
#[test]
fn a_minus_zero_and_a_full_turn_are_judged_as_a0() {
    let mut l = program(&["G1 X20 S500 F1000"]);
    let i = l.iter().position(|s| s == "G0 A0").expect("the A0 line");
    l[i] = "G0 A-0.0".to_owned();
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        vec![line_of(&l, "G0 Z30"), line_of(&l, "G0 A-0.0")],
        "{:?}",
        blocks(&r)
    );
    assert_eq!(r.count(code::BURN_OUTSIDE), 0);
    let l = program(&["G1 S0", "G0 A360", "G1 X25 S500 F1000"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::UNSUPPORTED_AXIS_MODE),
        vec![
            line_of(&l, "G0 Z30"),
            line_of(&l, "G0 A0"),
            line_of(&l, "G0 A360")
        ],
        "{:?}",
        blocks(&r)
    );
    assert_eq!(
        lines_of(&r, code::BURN_OUTSIDE),
        vec![line_of(&l, "G1 X25 S500 F1000")]
    );
}
