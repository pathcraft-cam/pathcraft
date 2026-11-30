//! Laser programs (roadmap M5.11, oracle.md §2b): the reader's laser mode (M4 dynamic power, S
//! as power), the beam off on every rapid and at the end, power within the machine's and the
//! head's range, no plunge semantics at a focus height, the head kept out of the part, and the
//! burnt track against the drawing; each with an injected fault the oracle must report.

mod common;
use common::*;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_laser;
use pathcraft_tool::Laser;

fn sheet() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -3.0), v(100.0, 100.0, 0.0)),
        v(0.0, 0.0, -3.0),
        v(100.0, 100.0, 0.0),
    );
    inp.tools.clear();
    inp
}

fn p2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// A 0.2 mm spot, 5 mm below the head; S1000 is full power. The drawing: a line from (10, 10)
/// to (50, 10), a circle of radius 5 about (30, 40) and a filled square 60..70 × 60..70.
fn laser() -> LaserInput {
    let circle: Vec<Vec2> = (0..=360)
        .map(|k| {
            let a = m::deg_to_rad(k as f64);
            p2(30.0 + 5.0 * m::cos(a), 40.0 + 5.0 * m::sin(a))
        })
        .collect();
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
        lines: vec![
            LaserLine {
                points: vec![p2(10.0, 10.0), p2(50.0, 10.0)],
                closed: false,
            },
            LaserLine {
                points: circle,
                closed: true,
            },
        ],
        fills: vec![vec![
            p2(60.0, 60.0),
            p2(70.0, 60.0),
            p2(70.0, 70.0),
            p2(60.0, 70.0),
        ]],
    }
}

const BURN_LINE: &str = "G1 X50 S500 F1000";

/// The program: retract, the line, the circle as one G2, the square filled by raster rows
/// 0.15 mm apart (the beam off between rows), M5, retract, M2.
fn body() -> Vec<String> {
    let mut b: Vec<String> = [
        "(PathCraft laser test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G54",
        "G0 Z5",
        "M4 S0",
        "G0 X10 Y10",
        "G0 Z0",
        BURN_LINE,
        "G1 S0",
        "G0 X35 Y40",
        "G2 X35 Y40 I-5 J0 S500 F800",
        "G1 S0",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    b.push("G0 X60 Y60.1".to_owned());
    let mut y = 60.1;
    let mut right = true;
    while y < 70.0 {
        b.push(format!(
            "G1 X{} S500 F2000",
            if right { "70" } else { "60" }
        ));
        right = !right;
        y += 0.15;
        if y < 70.0 {
            b.push(format!("G1 Y{} S0", f(y)));
        }
    }
    b.extend(["G1 S0", "M5", "G0 Z5", "M2"].iter().map(|s| s.to_string()));
    b
}

fn run(lines: &[String]) -> Report {
    run_with(lines, &laser())
}

fn run_with(lines: &[String], l: &LaserInput) -> Report {
    let files = [pathcraft_oracle::ProgramFile {
        name: "laser".to_owned(),
        text: text(lines),
        tool: None,
    }];
    verify_laser(&files, &sheet(), l)
}

fn replace(lines: &[String], old: &str, new: &str) -> Vec<String> {
    let mut found = false;
    let out = lines
        .iter()
        .map(|l| {
            if l == old && !found {
                found = true;
                new.to_owned()
            } else {
                l.clone()
            }
        })
        .collect();
    assert!(found, "no line {old}");
    out
}

#[test]
fn a_laser_program_on_its_drawing_passes_and_burns_it() {
    let r = run(&body());
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNBURNT), 0, "{:?}", r.findings);
    let cov = r.metrics.laser_coverage_pct.unwrap();
    assert!(cov > 99.9, "{cov}");
    // The circle's chords lie within the chord error of the arc.
    let off = r.metrics.laser_off_track_mm.unwrap();
    assert!(off < 0.01, "{off}");
    // No cutter is simulated: no stock grid, no leftover, no rapid clearance at focus height.
    assert_eq!(r.metrics.grid_cells, 0);
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0);
    assert_eq!(r.count(code::RAPID_CLEARANCE), 0);
}

#[test]
fn a_rapid_with_the_beam_on_is_reported_at_its_line() {
    let lines = replace(&body(), "G1 S0", "G1 S300");
    let r = run(&lines);
    assert!(!r.pass);
    let f = r
        .with_code(code::BEAM_ON_RAPID)
        .next()
        .expect("beam_on_rapid");
    assert_eq!(f.line, line_of(&lines, "G0 X35 Y40"));
}

#[test]
fn the_beam_left_on_at_the_end_is_reported() {
    // Without M5, and the last S0 burning instead, the beam is still on at M2.
    let mut lines = body();
    lines.retain(|l| l != "M5" && l != "G0 Z5");
    let last_s0 = lines.iter().rposition(|l| l == "G1 S0").unwrap();
    lines[last_s0] = "G1 X60 S400".to_owned();
    let r = run(&lines);
    assert!(!r.pass);
    let f = r
        .with_code(code::BEAM_ON_AT_END)
        .next()
        .expect("beam_on_at_end");
    assert_eq!(f.line, line_of(&lines, "M2"));
    // A file that simply stops with the beam on is reported at its last line.
    let cut: Vec<String> = body().into_iter().take_while(|l| l != "G1 S0").collect();
    let r = run(&cut);
    let f = r
        .with_code(code::BEAM_ON_AT_END)
        .next()
        .expect("beam_on_at_end");
    assert_eq!(f.line, cut.len());
}

#[test]
fn power_outside_the_machine_or_the_head_is_reported() {
    // S1200 is 1.2 of full power.
    let lines = replace(&body(), BURN_LINE, "G1 X50 S1200 F1000");
    let r = run(&lines);
    assert!(!r.pass);
    let f = r.with_code(code::POWER_LIMIT).next().expect("power_limit");
    assert!((f.value.unwrap() - 1.2).abs() < 1e-12);
    // The head allows at most 0.4: S500 is past it; S400 is not.
    let mut l = laser();
    l.head.power_max = 0.4;
    let r = run_with(&body(), &l);
    assert!(r.count(code::POWER_LIMIT) > 0);
    let low: Vec<String> = body().iter().map(|s| s.replace("S500", "S400")).collect();
    let r = run_with(&low, &l);
    assert_eq!(r.count(code::POWER_LIMIT), 0, "{:?}", blocks(&r));
    // The machine's lowest burning power 0.6: S500 is below it.
    let mut m = laser();
    m.power_min = 0.6;
    assert!(run_with(&body(), &m).count(code::POWER_LIMIT) > 0);
}

#[test]
fn m3_constant_power_blocks_in_laser_mode() {
    let lines = replace(&body(), "M4 S0", "M3 S0");
    let r = run(&lines);
    assert!(!r.pass);
    let f = r
        .with_code(code::UNSUPPORTED_CONSTRUCT)
        .next()
        .expect("W-LASERM3");
    assert_eq!(f.detail.as_deref(), Some("W-LASERM3"));
    assert_eq!(f.line, line_of(&lines, "M3 S0"));
}

/// The line burnt `dy` off the drawn one: past the track tolerance (0.05 mm) it is reported,
/// within it it is not.
fn shifted(dy: f64) -> Report {
    let lines = replace(&body(), "G0 X10 Y10", &format!("G0 X10 Y{}", f(10.0 + dy)));
    run(&lines)
}

#[test]
fn a_burn_off_the_drawing_is_reported_and_one_within_the_tolerance_is_not() {
    let r = shifted(0.2);
    assert!(!r.pass);
    let f = r
        .with_code(code::BURN_OUTSIDE)
        .next()
        .expect("burn_outside");
    assert!((f.value.unwrap() - 0.2).abs() < 1e-9, "{f:?}");
    assert_eq!(f.line, line_of(&body(), BURN_LINE));
    // Just past the tolerance.
    let r = shifted(0.06);
    assert!(r.count(code::BURN_OUTSIDE) > 0, "{:?}", r.findings);
    // Within it.
    let r = shifted(0.04);
    assert_eq!(r.count(code::BURN_OUTSIDE), 0, "{:?}", blocks(&r));
    assert!(r.pass, "{:?}", blocks(&r));
}

#[test]
fn a_burn_far_from_any_drawing_is_reported_with_a_lower_bound() {
    let lines = replace(&body(), "G0 X10 Y10", "G0 X10 Y25");
    let r = run(&lines);
    let f = r
        .with_code(code::BURN_OUTSIDE)
        .next()
        .expect("burn_outside");
    assert!(f.message.contains("more than"), "{}", f.message);
    assert!(f.value.unwrap() >= 0.5);
}

#[test]
fn the_head_must_stay_out_of_the_part_and_a_focus_move_is_no_plunge() {
    // Focus 6 mm below the top: the head, 5 mm above the focus, is 1 mm into the sheet.
    let lines = replace(&body(), "G0 Z0", "G0 Z-6");
    let r = run(&lines);
    assert!(!r.pass);
    let rapid = r
        .with_code(code::HEAD_CONTACT)
        .next()
        .expect("head_contact");
    assert!((rapid.value.unwrap() - 1.0).abs() < 1e-9, "{rapid:?}");
    // Focus lowered 2 mm into the material while burning (cutting in passes): no plunge,
    // ramp or spindle finding, and the head (3 mm above the top) is clear.
    let lines = replace(&body(), BURN_LINE, "G1 X50 Z-2 S500 F1000");
    let r = run(&lines);
    assert_eq!(r.count(code::RAMP_ANGLE), 0);
    assert_eq!(r.count(code::SPINDLE_OFF_CUT), 0);
    assert_eq!(r.count(code::HEAD_CONTACT), 0, "{:?}", blocks(&r));
    // Lowered 5.5 mm while burning: the head enters the sheet by 0.5 mm along the move.
    let lines = replace(&body(), BURN_LINE, "G1 X50 Z-5.5 S500 F1000");
    let r = run(&lines);
    let f = r
        .with_code(code::HEAD_CONTACT)
        .next()
        .expect("head_contact");
    assert_eq!(f.line, line_of(&lines, "G1 X50 Z-5.5 S500 F1000"));
    assert!((f.value.unwrap() - 0.5).abs() < 1e-6, "{f:?}");
}

#[test]
fn an_unburnt_part_of_the_drawing_is_a_warning_with_the_coverage() {
    // The line burnt only to x = 30: 20 of its 40 mm stay unburnt.
    let lines = replace(&body(), BURN_LINE, "G1 X30 S500 F1000");
    let r = run(&lines);
    assert!(r.pass, "{:?}", blocks(&r));
    let w = r.with_code(code::UNBURNT).next().expect("unburnt");
    assert!(w.message.contains("mm of drawn lines"), "{}", w.message);
    let cov = r.metrics.laser_coverage_pct.unwrap();
    assert!(cov < 99.0 && cov > 50.0, "{cov}");
}

#[test]
fn bad_laser_data_is_invalid_input() {
    for bad in [
        {
            let mut l = laser();
            l.head.spot_d = 0.0;
            l
        },
        {
            let mut l = laser();
            l.s_full = f64::NAN;
            l
        },
        {
            let mut l = laser();
            l.power_min = 0.9;
            l.power_max = 0.5;
            l
        },
        {
            let mut l = laser();
            l.fills = vec![vec![p2(0.0, 0.0), p2(1.0, 0.0)]];
            l
        },
    ] {
        let r = run_with(&body(), &bad);
        assert!(!r.pass);
        assert!(r.count(code::INVALID_INPUT) > 0, "{:?}", blocks(&r));
    }
}

#[test]
fn the_head_must_not_touch_a_fixture() {
    // A clamp 3 mm high over x 20..24, y 8..12: the head, 5 mm above the focus at the top,
    // clears it; with the clamp 6 mm high the line's head passes through it.
    for (top, hit) in [(3.0, false), (6.0, true)] {
        let mut inp = sheet();
        inp.fixtures = vec![pathcraft_oracle::KeepOut {
            name: "clamp".to_owned(),
            min: v(20.0, 8.0, 0.0),
            max: v(24.0, 12.0, top),
            frame: pathcraft_oracle::FixtureFrame::Workpiece,
        }];
        let files = [pathcraft_oracle::ProgramFile {
            name: "laser".to_owned(),
            text: text(&body()),
            tool: None,
        }];
        let r = verify_laser(&files, &inp, &laser());
        assert_eq!(r.count(code::FIXTURE_CONTACT) > 0, hit, "{:?}", blocks(&r));
    }
}
