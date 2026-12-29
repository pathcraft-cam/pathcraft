//! Laser programs on a rotary setup (M7.8, M7.22; oracle.md §2b item 6): the beam checks of M5's
//! laser programs on moves with the part turned (a rapid with the beam on, the power range, the
//! beam on at the end), and the geometric ones judged in the machine frame (M7.22): the head
//! against the part, the stock and the fixtures at a turned angle and along a turning move, a
//! rotation holding the head on or beyond the clearance cylinder (D64), and the burnt track
//! against a wrapped drawing. Moves before the first A word stay refused (D66).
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
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::Wrap;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_laser;
use pathcraft_oracle::verify_laser_wrapped;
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
    run_with(l, &rod(), &laser(), None)
}

fn run_with(l: &[String], inp: &VerifyInput, lz: &LaserInput, wrap: Option<&Wrap>) -> Report {
    let files = [ProgramFile {
        name: "laser".to_owned(),
        text: text(l),
        tool: None,
    }];
    match wrap {
        None => verify_laser(&files, inp, lz),
        Some(w) => verify_laser_wrapped(&files, inp, lz, w),
    }
}

fn lines_of(r: &Report, code: &str) -> Vec<usize> {
    let mut v: Vec<usize> = r.with_code(code).map(|f| f.line).collect();
    v.sort_unstable();
    v
}

/// The findings of `code`, refused by name: what is not judged is named.
fn refused_by_name(r: &Report) {
    for f in r.with_code(code::UNSUPPORTED_AXIS_MODE) {
        assert!(
            f.message.contains("track") || f.message.contains("D66"),
            "{}",
            f.message
        );
    }
}

/// The program of `program`, the focus raised to Z15 before `body` (the head 20 mm above the
/// axis, on the clearance cylinder), so the body may turn A.
fn raised(body: &[&str]) -> Vec<String> {
    let mut b = vec!["G0 Z15"];
    b.extend(body);
    program(&b)
}

fn findings_at<'r>(
    r: &'r Report,
    code: &'r str,
    line: usize,
) -> Vec<&'r pathcraft_oracle::Finding> {
    r.with_code(code).filter(|f| f.line == line).collect()
}

/// The moves up to the first A word are refused (D66); after it, a program at A0 burning on the
/// drawing passes the rest, the burnt track among them.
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

/// A rotation with the beam on is `beam_on_rapid`; one with the beam off and the head on the
/// cylinder raises nothing.
#[test]
fn a_rotary_rapid_with_the_beam_on_is_found() {
    let l = raised(&["M4 S500", "G0 A90", "S0"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::BEAM_ON_RAPID),
        vec![line_of(&l, "G0 A90")],
        "{:?}",
        blocks(&r)
    );
    let l = raised(&["G0 A90"]);
    let r = run(&l);
    assert_eq!(r.count(code::BEAM_ON_RAPID), 0);
    assert!(findings_at(&r, code::RAPID_CLEARANCE, line_of(&l, "G0 A90")).is_empty());
}

/// D64 for a laser: a rotation holds the head's lowest point (focus_distance, 5 mm, above the
/// focus) on or beyond `safe_r` (20 mm) at the move's lower end. Focus at Z15 passes; 1 µm
/// lower, past the height noise, is `rapid_clearance` at its line.
#[test]
fn a_rotation_holds_the_head_on_the_clearance_cylinder() {
    for (z, refused) in [("15", false), ("14.999", true), ("10", true)] {
        let lift = format!("G0 Z{z}");
        let l = program(&[lift.as_str(), "G0 A90"]);
        let r = run(&l);
        let got = findings_at(&r, code::RAPID_CLEARANCE, line_of(&l, "G0 A90"));
        assert_eq!(got.len(), usize::from(refused), "Z{z}: {:?}", blocks(&r));
        if let Some(f) = got.first() {
            assert!(f.message.contains("laser head"), "{}", f.message);
        }
    }
}

/// At a turned angle the head is judged against the stock (a Ø20 cylinder here, in closed
/// form) and the part: focus at Z4.99 puts the head's lowest point 0.01 mm into the stock at
/// A30; at Z5 it touches it.
#[test]
fn the_head_meets_the_stock_at_a_turned_angle() {
    for (z, hit) in [("5", false), ("4.99", true)] {
        let feed = format!("G1 X20 Z{z} F1000");
        let l = raised(&["G0 A30", feed.as_str(), "G0 Z15"]);
        let r = run(&l);
        let got: Vec<_> = findings_at(&r, code::HEAD_CONTACT, line_of(&l, &feed))
            .into_iter()
            .filter(|f| f.detail.as_deref() == Some("stock"))
            .collect();
        assert_eq!(got.len(), usize::from(hit), "Z{z}: {:?}", blocks(&r));
        if let Some(f) = got.first() {
            assert!((f.value.unwrap() - 0.01).abs() < 1e-6, "{f:?}");
        }
    }
}

/// The part's edge, 6√2 mm from the axis, stands under the head at A45: the head reaches it
/// 0.01 mm past its tip, and stops 0.01 mm short of it.
#[test]
fn the_head_meets_the_part_at_a_turned_angle() {
    let edge = 6.0 * std::f64::consts::SQRT_2 - 5.0;
    for (dz, hit) in [(0.01, false), (-0.01, true)] {
        let feed = format!("G1 X20 Z{} F1000", f(edge + dz));
        let l = raised(&["G0 A45", feed.as_str(), "G0 Z15"]);
        let r = run(&l);
        let part = findings_at(&r, code::HEAD_CONTACT, line_of(&l, &feed))
            .into_iter()
            .filter(|f| f.detail.as_deref() == Some("part"))
            .count();
        assert_eq!(part, usize::from(hit), "{dz}: {:?}", blocks(&r));
    }
}

/// A feed that turns A from 0 to 90 with the head's lowest point 8.4 mm above the axis passes
/// over the part's edge (8.485 mm) only half way: `head_contact` on the part at its line. At
/// 8.52 mm, more than the pieces' bound above the edge, the part is not met.
#[test]
fn the_head_meets_the_part_along_a_turning_move() {
    for (z, hit) in [("3.4", true), ("3.52", false)] {
        let lower = format!("G1 Z{z} F1000");
        let l = raised(&[lower.as_str(), "G93 G1 X20 A90 F10", "G94 G0 Z15"]);
        let r = run(&l);
        let part = findings_at(&r, code::HEAD_CONTACT, line_of(&l, "G93 G1 X20 A90 F10"))
            .into_iter()
            .filter(|f| f.detail.as_deref() == Some("part"))
            .count();
        assert_eq!(part, usize::from(hit), "Z{z}: {:?}", blocks(&r));
        // At the move's ends the head stands over a face, 2.4 mm above it or more.
        let at_lower = findings_at(&r, code::HEAD_CONTACT, line_of(&l, &lower))
            .into_iter()
            .filter(|f| f.detail.as_deref() == Some("part"))
            .count();
        assert_eq!(at_lower, 0);
    }
}

/// A workpiece-frame clamp 15 mm from the axis in the direction (0, √½, √½) stands straight
/// under the head at A45: `fixture_contact`; at A0 the head passes beside it.
#[test]
fn a_workpiece_fixture_turns_with_the_part() {
    let c = 15.0 * std::f64::consts::FRAC_1_SQRT_2;
    let mut inp = rod();
    inp.fixtures.push(KeepOut {
        name: "clamp".into(),
        min: v(14.0, c - 0.5, c - 0.5),
        max: v(16.0, c + 0.5, c + 0.5),
        frame: FixtureFrame::Workpiece,
    });
    for (a, hit) in [("45", true), ("0", false)] {
        let turn = format!("G0 A{a}");
        let l = raised(&[turn.as_str(), "G1 Z10 F1000", "G1 X20 F1000", "G0 Z15"]);
        let r = run_with(&l, &inp, &laser(), None);
        assert_eq!(
            findings_at(&r, code::FIXTURE_CONTACT, line_of(&l, "G1 X20 F1000")).len(),
            usize::from(hit),
            "A{a}: {:?}",
            blocks(&r)
        );
    }
}

/// Without a wrapped drawing, the track of a burning move with the part turned is refused by
/// name; the head is judged all the same.
#[test]
fn a_turned_burn_without_a_wrap_refuses_its_track_by_name() {
    let l = raised(&[
        "G0 A90",
        "G1 Z10 F1000",
        "G1 X15 S500 F1000",
        "G1 S0",
        "G0 Z15",
    ]);
    let r = run(&l);
    let refused = findings_at(
        &r,
        code::UNSUPPORTED_AXIS_MODE,
        line_of(&l, "G1 X15 S500 F1000"),
    );
    assert_eq!(refused.len(), 1, "{:?}", blocks(&r));
    assert!(
        refused[0].message.contains("wrapped"),
        "{}",
        refused[0].message
    );
    assert_eq!(r.count(code::BURN_OUTSIDE), 0);
}

/// The wrap of the tests: on the rotary axis (A about +X through the origin), radius 10.
fn wrap() -> Wrap {
    Wrap {
        origin: v(0.0, 0.0, 0.0),
        axis: v(1.0, 0.0, 0.0),
        radius: 10.0,
    }
}

/// A wrapped drawing: one line around the axis at x = 10 from s = 0 to the arc of 30° at the
/// wrap radius, and one along the axis at that s from x = 10 to 20.
fn wrapped_laser(dx: f64) -> LaserInput {
    let s = 10.0 * 30f64.to_radians();
    let mut l = laser();
    l.lines = vec![
        LaserLine {
            points: vec![Vec2::new(10.0 + dx, 0.0), Vec2::new(10.0 + dx, s)],
            closed: false,
        },
        LaserLine {
            points: vec![Vec2::new(10.0, s), Vec2::new(20.0, s)],
            closed: false,
        },
    ];
    l
}

/// The burnt track on a wrapped drawing: a turn of A burns around the axis, a move along X at
/// A30 along it, both on the drawing. A drawing 0.06 mm off the burn is `burn_outside`, 0.04 mm
/// is not (`laser_track_mm` 0.05, as on the plane).
#[test]
fn the_track_is_judged_on_a_wrapped_drawing() {
    let l = program(&[
        "G1 S500 F1000",
        "G93 G1 A30 F10",
        "G94 G1 X20 F1000",
        "G1 S0",
        "G0 Z15",
        "G0 A0",
    ]);
    let r = run_with(&l, &rod(), &wrapped_laser(0.0), Some(&wrap()));
    assert_eq!(r.count(code::BURN_OUTSIDE), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNBURNT), 0, "{:?}", blocks(&r));
    assert!((r.metrics.laser_coverage_pct.unwrap() - 100.0).abs() < 1e-9);
    for (dx, outside) in [(0.06, true), (0.04, false)] {
        let r = run_with(&l, &rod(), &wrapped_laser(dx), Some(&wrap()));
        assert_eq!(
            lines_of(&r, code::BURN_OUTSIDE).contains(&line_of(&l, "G93 G1 A30 F10")),
            outside,
            "{dx}: {:?}",
            blocks(&r)
        );
        if let Some(f) = r.with_code(code::BURN_OUTSIDE).next() {
            // The point is in the WCS, on the cylinder.
            let p = f.at.unwrap();
            assert!(
                ((p[1] * p[1] + p[2] * p[2]).sqrt() - 10.0).abs() < 1e-6,
                "{p:?}"
            );
        }
    }
}

/// A drawing across the seam (s from −2 to 2 mm) burnt by a turn across it at A ≥ 348°: the
/// track compares `s` modulo the circumference.
#[test]
fn the_track_crosses_the_seam() {
    let mut lz = laser();
    lz.lines = vec![LaserLine {
        points: vec![Vec2::new(10.0, -2.0), Vec2::new(10.0, 2.0)],
        closed: false,
    }];
    let a0 = 360.0 - (2.0f64 / 10.0).to_degrees();
    let a1 = 360.0 + (2.0f64 / 10.0).to_degrees();
    let (t0, t1) = (format!("G0 A{}", f(a0)), format!("G93 G1 A{} F10", f(a1)));
    let l = raised(&[
        t0.as_str(),
        "G1 Z10 F1000",
        "M4 S500",
        t1.as_str(),
        "G94 G1 S0",
        "G0 Z15",
    ]);
    let r = run_with(&l, &rod(), &lz, Some(&wrap()));
    assert_eq!(r.count(code::BURN_OUTSIDE), 0, "{:?}", blocks(&r));
    assert!(
        r.metrics.laser_coverage_pct.unwrap() > 99.0,
        "{:?}",
        r.metrics
    );
}

/// A burning move that takes the focus off the line straight above the axis (a move in Y) is
/// refused for the track by name on a wrapped drawing.
#[test]
fn a_burn_off_the_ray_from_the_axis_is_refused_on_a_wrapped_drawing() {
    let l = program(&["G1 Y2 S500 F1000", "G1 S0"]);
    let r = run_with(&l, &rod(), &wrapped_laser(0.0), Some(&wrap()));
    let refused = findings_at(
        &r,
        code::UNSUPPORTED_AXIS_MODE,
        line_of(&l, "G1 Y2 S500 F1000"),
    );
    assert_eq!(refused.len(), 1, "{:?}", blocks(&r));
    assert!(
        refused[0].message.contains("straight above"),
        "{}",
        refused[0].message
    );
}

/// Review of #274: a burn off the line above the axis with the focus off the wrap radius lands
/// at another angle than the focus's radial projection (`G0 Y-5 / G0 Z5`, then a burn along X
/// at A0: the beam meets the cylinder at s = −7.854, the projection says −5.236). Refused by
/// name for the track, never judged at the projection.
#[test]
fn a_burn_off_the_line_above_the_axis_is_refused_on_a_wrapped_drawing() {
    let mut lz = laser();
    lz.lines = vec![LaserLine {
        points: vec![Vec2::new(10.0, -7.854), Vec2::new(20.0, -7.854)],
        closed: false,
    }];
    let l = program(&[
        "G0 Z15",
        "G0 Y-5",
        "G0 Z5",
        "G1 S500 F1000",
        "G1 X20",
        "G1 S0",
    ]);
    let r = run_with(&l, &rod(), &lz, Some(&wrap()));
    let refused = findings_at(&r, code::UNSUPPORTED_AXIS_MODE, line_of(&l, "G1 X20"));
    assert_eq!(refused.len(), 1, "{:?}", blocks(&r));
    assert!(
        refused[0].message.contains("straight above"),
        "{}",
        refused[0].message
    );
    assert!(!r.pass);
}

/// A wrap off the joint's line is `invalid_input`.
#[test]
fn a_wrap_off_the_joint_line_is_refused() {
    let l = program(&["G1 X20 S500 F1000"]);
    let mut w = wrap();
    w.origin = v(0.0, 0.5, 0.0);
    let r = run_with(&l, &rod(), &wrapped_laser(0.0), Some(&w));
    assert!(
        r.with_code(code::INVALID_INPUT)
            .any(|f| f.message.contains("wrap")),
        "{:?}",
        blocks(&r)
    );
}

/// The power range is judged with the part turned: S1001 at A90 is past full power.
#[test]
fn the_power_range_is_judged_with_the_part_turned() {
    let l = raised(&["G0 A90", "G1 Z10 F1000", "G1 X15 S1000", "G1 X20 S1001"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::POWER_LIMIT),
        vec![line_of(&l, "G1 X20 S1001")],
        "{:?}",
        blocks(&r)
    );
}

/// The beam on at the end is judged after moves with the part turned, and not raised when the
/// beam ends off.
#[test]
fn the_beam_on_at_the_end_is_judged_after_a_rotation() {
    let mut l = raised(&["G0 A90", "G1 Z10 F1000", "G1 X15 S500"]);
    let r = run(&l);
    assert_eq!(r.count(code::BEAM_ON_AT_END), 0);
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
    let l = raised(&["G0 A90", "G93 G1 X20 A180 F41", "G94"]);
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

/// Under a plane clearance a laser program's rotation stays refused as rotary work without the
/// cylinder.
#[test]
fn a_rotation_under_a_plane_clearance_stays_refused() {
    let mut inp = rod();
    inp.expect.clearance = Clearance::Plane { z: 25.0 };
    let l = program(&["G0 A90"]);
    let r = run_with(&l, &inp, &laser(), None);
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
        assert!(f.message.contains("D66"), "{}", f.message);
    }
}

/// A−0.0 and A360 put the part where A0 does, exactly: the burnt track is judged on the plane
/// again after them (one off the drawing is `burn_outside`).
#[test]
fn a_minus_zero_and_a_full_turn_are_judged_as_a0() {
    let mut l = program(&["G1 X20 S500 F1000"]);
    let i = l.iter().position(|s| s == "G0 A0").expect("the A0 line");
    l[i] = "G0 A-0.0".to_owned();
    let r = run(&l);
    assert_eq!(r.count(code::BURN_OUTSIDE), 0, "{:?}", blocks(&r));
    let l = raised(&["G0 A360", "G1 Z10 F1000", "G1 X25 S500 F1000"]);
    let r = run(&l);
    assert_eq!(
        lines_of(&r, code::BURN_OUTSIDE),
        vec![line_of(&l, "G1 X25 S500 F1000")]
    );
}
