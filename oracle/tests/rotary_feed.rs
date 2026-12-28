//! Feed moves whose tool axis turns (M7.6; oracle.md §2 step 1b and step 2, "Rotary feeds"):
//! the sweep of a joint-linear move on the tri-dexel stock, the checks along it, the rotary
//! feed limits in G93 and G94, and the report's `motion` records (tip speeds, joint rates, the
//! reconstructed pose path). Hand-written programs, each fault just past its limit and found at
//! its line.
//!
//! The machine is a fourth axis (A about X through the WCS origin, D63), `safe_r` 20 mm, T1 the
//! 6 mm flat cutter. The stock is a Ø20 × 40 mm cylinder about the axis, the part a
//! 40 × 12 × 12 mm bar inside it, whose edges stand 6√2 ≈ 8.485 mm from the axis. A groove
//! wrapped round the stock at a tip height between the faces (6 mm) and the edges passes over
//! an edge only while the joint turns: at its ends the tool stands over a face.

mod common;
use common::*;
use pathcraft_gcode::Profile;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::fk;
use pathcraft_oracle::verify;

/// The part's edge: its distance from the axis.
const EDGE: f64 = 8.485_281_374_238_57;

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

fn rotary_program(body: &[String]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary feed test)",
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
    l.extend(body.iter().cloned());
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

/// The tool brought in from beside the stock's end at tip height `z` (the tri-dexel's rapid
/// check reads a retract from a groove's end wall as contact, issue #140, so every groove here
/// runs out past the stock's other end before the retract).
fn lead_in(z: f64) -> Vec<String> {
    vec![
        "G0 X-5 Y0".to_owned(),
        "G0 Z11".to_owned(),
        format!("G1 Z{} F300", f(z)),
        "G1 X5 F300".to_owned(),
    ]
}

/// A groove at tip height `z` along X from 5 to 45, past the stock's end at 40, while A turns
/// from 0 to `turn` degrees in one inverse-time move of feed `f_inv` (1/min).
fn groove(z: f64, turn: f64, f_inv: f64) -> Vec<String> {
    let mut b = lead_in(z);
    b.push(format!("G93 G1 X45 A{} F{}", f(turn), f(f_inv)));
    b.push("G94".to_owned());
    rotary_program(&b)
}

/// To `a` degrees at X25 and back to 0 at X45 in two inverse-time moves.
fn there_and_back(z: f64, a: f64) -> Vec<String> {
    let mut b = lead_in(z);
    b.push(format!("G93 G1 X25 A{} F10", f(a)));
    b.push("G1 X45 A0 F10".to_owned());
    b.push("G94".to_owned());
    rotary_program(&b)
}

fn the_turning_line(l: &[String]) -> usize {
    l.iter()
        .position(|s| s.starts_with("G93"))
        .expect("a G93 line")
        + 1
}

fn blocks_at(r: &Report, code: &str) -> Vec<usize> {
    r.with_code(code).map(|f| f.line).collect()
}

/// A wrapped groove above the part's edges: the move turns the tool axis through 90°, the
/// stock is cut along it, and nothing blocks.
#[test]
fn a_wrapped_groove_is_cut_and_passes() {
    let l = groove(9.0, 90.0, 10.0);
    let r = verify(&text(&l), &rod());
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(r.metrics.tri_dexel);
    assert!(r.metrics.removed_volume_mm3 > 0.0);
    // The bound of the pieces is within the sweep tolerance (the arc chords' cell / 20).
    let eps = tolerances().arc_chord_cell_fraction * 0.5;
    assert!(r.metrics.fk_subdivision_mm > 0.0 && r.metrics.fk_subdivision_mm <= eps);
    // One record: the G93 move; the G94 moves are not listed.
    assert_eq!(r.motion.len(), 1);
    let m = &r.motion[0];
    assert_eq!(m.line, the_turning_line(&l));
    assert_eq!(m.feed_mode, "inverse_time");
    assert_eq!(m.minutes, 0.1);
    assert!((m.joint_rates["A"] - 900.0).abs() < 1e-9);
    assert!((m.joint_rates["X"] - 400.0).abs() < 1e-9);
    assert_eq!(m.joint_rates["Z"], 0.0);
}

/// The groove a little lower crosses an edge of the part mid-turn: a gouge at the move's line.
/// At either end of the move the tool stands over a face, 2.5 mm above it.
#[test]
fn a_gouge_while_the_axis_turns_is_found() {
    let inp = rod();
    let tol = tolerances().gouge_mm;
    // Just past the gouge tolerance.
    let deep = EDGE - tol - 0.005;
    let l = groove(deep, 90.0, 10.0);
    let r = verify(&text(&l), &inp);
    assert_eq!(
        blocks_at(&r, code::GOUGE),
        vec![the_turning_line(&l)],
        "{:?}",
        blocks(&r)
    );
    let g = r.with_code(code::GOUGE).next().unwrap();
    assert!(g.value.unwrap() > tol);
    // The same move from A0 to A30 never comes over an edge.
    let l = there_and_back(deep, 30.0);
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    // Above the edge by more than the pieces' bound less the gouge tolerance (the cutter grown
    // by the bound, 0.025 mm at the 0.5 mm cell):
    // no gouge.
    let l = groove(EDGE + 0.02, 90.0, 10.0);
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
}

/// A workpiece-frame clamp the tool meets only half way through the turn, where the tool axis
/// points along (0, √½, √½): `fixture_contact` at the move's line.
#[test]
fn a_fixture_met_mid_turn_is_found() {
    let mut inp = rod();
    let c = 11.0 * std::f64::consts::FRAC_1_SQRT_2;
    inp.fixtures.push(KeepOut {
        name: "clamp".into(),
        min: v(24.5, c - 0.5, c - 0.5),
        max: v(25.5, c + 0.5, c + 0.5),
        frame: FixtureFrame::Workpiece,
    });
    let l = groove(9.0, 90.0, 10.0);
    let r = verify(&text(&l), &inp);
    assert_eq!(
        blocks_at(&r, code::FIXTURE_CONTACT),
        vec![the_turning_line(&l)],
        "{:?}",
        blocks(&r)
    );
    // Turning only to 15° the tool, 3 mm wide, passes 5.5 mm from the clamp's centre.
    let l = there_and_back(9.0, 15.0);
    assert!(verify(&text(&l), &inp).pass);
}

/// A shank shorter than the groove's depth: `shank_contact` along the turning move.
#[test]
fn the_shank_is_judged_along_a_turning_move() {
    let mut inp = rod();
    let mut t = flat_tool(1, 6.0);
    t.flute_length = 0.5;
    t.stickout = 30.0;
    inp.tools.insert(1, t);
    let l = groove(9.0, 90.0, 10.0);
    let r = verify(&text(&l), &inp);
    assert!(
        blocks_at(&r, code::SHANK_CONTACT).contains(&the_turning_line(&l)),
        "{:?}",
        blocks(&r)
    );
}

/// The rotary joint's rate in G93 is `|ΔA| · F`: 90° at F40 is the limit of 3600 deg/min, at
/// F40.1 it is past it.
#[test]
fn the_rotary_rate_in_inverse_time_is_held_to_max_feed() {
    let inp = rod();
    let l = groove(9.0, 90.0, 40.0);
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let l = groove(9.0, 90.0, 40.1);
    let r = verify(&text(&l), &inp);
    assert_eq!(blocks_at(&r, code::FEED_LIMIT), vec![the_turning_line(&l)]);
    let f = r.with_code(code::FEED_LIMIT).next().unwrap();
    assert_eq!(f.detail.as_deref(), Some("axis A"));
    assert!((f.value.unwrap() - 3609.0).abs() < 1e-9);
}

/// A rotary axis without an entry in the machine's limits is held to the chain's own rate
/// for the joint (3600 deg/min), never skipped.
#[test]
fn a_rotary_axis_without_limits_is_held_to_the_chains_rate() {
    let mut inp = rod();
    inp.limits.axes.retain(|a| a.name != 'A');
    let l = groove(9.0, 90.0, 40.1);
    let r = verify(&text(&l), &inp);
    let f: Vec<_> = r
        .with_code(code::FEED_LIMIT)
        .filter(|f| f.line == the_turning_line(&l))
        .collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert!(f[0].message.contains("kinematic chain"), "{}", f[0].message);
    assert_eq!(f[0].limit, Some(3600.0));
}

/// The tip's speed over the part is reported, not held to a limit: `max_cut_feed` limits the
/// linear axes' speed (here 400 mm/min of X), and a limit on the workpiece-frame tip is an
/// open owner question (M7.6).
#[test]
fn the_tip_speed_is_reported_not_held_to_max_cut_feed() {
    let mut inp = rod();
    let l = groove(9.0, 90.0, 10.0);
    let r = verify(&text(&l), &inp);
    let m = &r.motion[0];
    assert!(m.tip_speed_max_mm_min > 400.0 * 1.01);
    inp.limits.max_cut_feed = 400.0;
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    // The linear axes' speed is still held to it.
    inp.limits.max_cut_feed = 399.0;
    let r = verify(&text(&l), &inp);
    assert_eq!(blocks_at(&r, code::FEED_LIMIT), vec![the_turning_line(&l)]);
}

/// G94 with rotary motion: on RS274NGC, F over the XYZ distance (A starts and stops with X),
/// and F in degrees per minute for A alone; on GRBL, whose documentation does not say which
/// distance F is for, `unsupported`.
#[test]
fn per_minute_rotary_feeds_follow_the_profile() {
    let mut inp = rod();
    // Past the stock's end, where the turns cut nothing.
    let body = |a: &str| {
        let mut b = lead_in(9.0);
        b.push("G1 X45 F300".to_owned());
        b.push(a.to_owned());
        rotary_program(&b)
    };
    // GRBL.
    let l = body("G1 X50 A90 F100");
    let r = verify(&text(&l), &inp);
    assert_eq!(blocks_at(&r, code::UNSUPPORTED), vec![l.len() - 4]);
    assert!(r.motion.is_empty());
    inp.dialect = Profile::rs274ngc();
    // 5 mm of X at F100: 0.05 min, so A turns at 1800 deg/min.
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let m = &r.motion[0];
    assert_eq!(m.feed_mode, "per_minute");
    assert!((m.minutes - 0.05).abs() < 1e-12);
    assert!((m.joint_rates["A"] - 1800.0).abs() < 1e-9);
    // With X: 90° over 5 mm, so A turns at 18·F deg/min; F200 is the limit, F200.1 past it.
    assert!(verify(&text(&body("G1 X50 A90 F200")), &inp).pass);
    let l = body("G1 X50 A90 F200.1");
    let r = verify(&text(&l), &inp);
    assert_eq!(blocks_at(&r, code::FEED_LIMIT), vec![l.len() - 4]);
    let f = r.with_code(code::FEED_LIMIT).next().unwrap();
    assert_eq!(f.detail.as_deref(), Some("axis A"));
    assert!((f.value.unwrap() - 3601.8).abs() < 1e-9);
    // A alone: F is degrees per minute.
    let l = body("G1 A90 F3600");
    assert!(verify(&text(&l), &inp).pass);
    let l = body("G1 A90 F3601");
    let r = verify(&text(&l), &inp);
    assert_eq!(blocks_at(&r, code::FEED_LIMIT), vec![l.len() - 4]);
}

/// The record's tip length and speeds against a dense polyline of the oracle's own forward
/// kinematics, and its path within its stated error of densely sampled poses.
#[test]
fn the_record_matches_a_densely_sampled_move() {
    let inp = rod();
    let l = groove(9.0, 75.0, 10.0);
    let r = verify(&text(&l), &inp);
    let m = &r.motion[0];
    let chain = fourth_axis();
    let at = |s: f64| fk::pose(&chain, &[5.0 + 40.0 * s, 0.0, 9.0, 75.0 * s]).expect("a pose");
    let n = 20_000;
    let mut len = 0.0;
    let (mut lo, mut hi) = (f64::INFINITY, 0.0f64);
    for i in 0..n {
        let (a, b) = (at(i as f64 / n as f64), at((i + 1) as f64 / n as f64));
        let d = (b.p - a.p).length();
        len += d;
        let speed = d * n as f64 / m.minutes;
        lo = lo.min(speed);
        hi = hi.max(speed);
    }
    assert!(
        (m.tip_length_mm - len).abs() < 1e-6 * len,
        "{} {len}",
        m.tip_length_mm
    );
    assert!((m.tip_speed_mm_min - len / m.minutes).abs() < 1e-5 * hi);
    assert!((m.tip_speed_max_mm_min - hi).abs() < 1e-3 * hi);
    assert!((m.tip_speed_min_mm_min - lo).abs() < 1e-3 * hi);
    // The per-point spread (D156): the least and largest speed over the average.
    let mean = len / m.minutes;
    let [low, high] = m.tip_speed_spread;
    assert!((low - lo / mean).abs() < 2e-3, "{low} {}", lo / mean);
    assert!((high - hi / mean).abs() < 2e-3, "{high} {}", hi / mean);
    // The path: ends exact, every dense pose within `path_error_mm` of its piece's chord.
    let p = &m.path;
    let err = m.path_error_mm.expect("a path");
    assert!(m.path_missing.is_none());
    assert!(p.len() >= 2 && err <= tolerances().arc_chord_cell_fraction * 0.5);
    let k = p.len() - 1;
    for i in 0..=1000 {
        let s = i as f64 / 1000.0;
        let j = ((s * k as f64).floor() as usize).min(k - 1);
        let t = s * k as f64 - j as f64;
        let chord = |a: [f64; 3], b: [f64; 3]| {
            v(
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            )
        };
        let q = at(s);
        let tip = chord(p[j].tip, p[j + 1].tip);
        let axis = chord(p[j].axis, p[j + 1].axis);
        assert!((q.p - tip).length() <= err + 1e-9);
        assert!((q.axis.get() - axis).length() <= err + 1e-9);
    }
}

/// A feed move that is the first to command A turns the joint from wherever it stood:
/// `start_unknown`.
#[test]
fn a_feed_move_that_sets_the_angle_is_refused() {
    let mut l = groove(9.0, 90.0, 10.0);
    l.retain(|s| s != "G0 A0");
    let r = verify(&text(&l), &rod());
    assert!(
        blocks_at(&r, code::START_UNKNOWN).contains(&the_turning_line(&l)),
        "{:?}",
        blocks(&r)
    );
}

/// The snapshots step the stock along a turning move as the checking run does.
#[test]
fn snapshots_cut_turning_moves_as_the_checking_run_does() {
    let inp = rod();
    let l = groove(9.0, 90.0, 10.0);
    let files = [ProgramFile {
        name: "groove.nc".into(),
        text: text(&l),
        tool: Some(1),
    }];
    let never = pathcraft_geom::Cancel::never();
    let end = SnapshotAt {
        file: 0,
        line: usize::MAX,
    };
    let snap = pathcraft_oracle::tri_dexel_snapshots(&files, &inp, &[end], &never).unwrap();
    let (_, judged) =
        pathcraft_oracle::verify_sequence_with_tri_dexel(&files, &inp, &never).unwrap();
    let (a, b) = (snap[0].as_ref().unwrap(), judged.as_ref().unwrap());
    let (nx, ny) = (a.grid.nx, a.grid.ny);
    for j in 0..ny {
        for i in 0..nx {
            assert_eq!(a.z_ray(i, j), b.z_ray(i, j));
        }
    }
}

/// A 3-axis or indexed program's report has no `motion` section, so its JSON (and every
/// golden of such programs) is unchanged (D27: the section is additive).
#[test]
fn a_three_axis_report_has_no_motion_section() {
    let inp = input(
        box_mesh(v(0.0, 0.0, 0.0), v(20.0, 20.0, 5.0)),
        v(0.0, 0.0, 0.0),
        v(20.0, 20.0, 10.0),
    );
    let l = program(&facing(0.0, 20.0, 0.0, 20.0, 5.0, 4.0));
    let r = verify(&text(&l), &inp);
    assert!(r.motion.is_empty());
    assert!(!r.to_json().contains("\"motion\""));
    // Nor has an indexed (M6) program, whose rotary joint turns in rapids only.
    let mut b = vec!["G0 A90".to_owned()];
    b.extend(lead_in(9.0));
    b.push("G1 X45 F300".to_owned());
    let l = rotary_program(&b);
    let r = verify(&text(&l), &rod());
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(!r.to_json().contains("\"motion\""));
}

/// Issue #160 (the owner's option (a)): a rapid straight along the tool axis over the part is
/// an approach or a retract at any index angle, though the forward kinematics leaves about
/// 1e-15 mm across the axis at an angle that is no multiple of 90°. M7.12's reproducer.
#[test]
fn a_rapid_along_the_tool_axis_over_the_part_passes_at_any_angle() {
    for a in ["30", "45", "-1", "420", "450.5", "510"] {
        let l = rotary_program(&[
            "G0 X0 Y0".to_owned(),
            "G0 Z20".to_owned(),
            format!("G0 X20 A{a}"),
            "G0 Z14".to_owned(),
            "G0 Z20".to_owned(),
        ]);
        let r = verify(&text(&l), &rod());
        assert!(r.pass, "A{a}: {:?}", blocks(&r));
    }
}

/// The relaxed check (D33): a rapid whose part across the tool axis is just past
/// `height_noise_mm` (1.01×) over the part below the cylinder is still `rapid_clearance`; one
/// at half of it is the approach it reads as.
#[test]
fn a_rapid_just_off_the_tool_axis_over_the_part_is_still_refused() {
    let noise = tolerances().height_noise_mm;
    for (k, refused) in [(1.01, true), (0.5, false)] {
        let y = k * noise;
        let descent = format!("G0 Y{y:.8} Z14");
        let l = rotary_program(&[
            "G0 X0 Y0".to_owned(),
            "G0 Z20".to_owned(),
            "G0 X20 A30".to_owned(),
            descent.clone(),
            "G0 Z20".to_owned(),
        ]);
        let r = verify(&text(&l), &rod());
        let at = blocks_at(&r, code::RAPID_CLEARANCE);
        if refused {
            assert_eq!(at, vec![line_of(&l, &descent)], "{k}: {:?}", blocks(&r));
        } else {
            assert!(r.pass, "{k}: {:?}", blocks(&r));
        }
    }
}

/// Issue #160, M7.10's case (#170): a retract straight up the tool axis from a slot in a
/// Ø52 bar under a Ø60 clearance cylinder, at A420, A480, A510 and A450.5.
#[test]
fn a_retract_from_a_slot_passes_at_unwrapped_angles() {
    let mut inp = rod();
    inp.part = box_mesh(v(5.0, -15.0, -15.0), v(50.0, 15.0, 15.0));
    inp.stock = StockShape::Cylinder {
        base: v(5.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 26.0,
        length: 45.0,
    };
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 30.0,
        unit_body_in_fixtures: true,
    };
    for a in ["420", "480", "510", "450.5"] {
        let l = rotary_program(&[
            "G0 X10 Y0".to_owned(),
            format!("G0 A{a}"),
            "G0 Z27".to_owned(),
            "G1 Z24 F800".to_owned(),
            "G1 X45".to_owned(),
            "G0 Z30".to_owned(),
        ]);
        let r = verify(&text(&l), &inp);
        assert!(r.pass, "A{a}: {:?}", blocks(&r));
    }
}

/// The per-point spread (D156, M7.23): an inverse-time move that turns no joint keeps its tip
/// speed, `[1, 1]`, and so does one that turns it at a constant distance from the axis; one
/// that turns it while that distance changes spreads around its average.
#[test]
fn each_move_reports_its_tip_speed_spread() {
    let r = verify(&text(&groove(9.0, 0.0, 10.0)), &rod());
    assert_eq!(r.motion.len(), 1, "{:?}", blocks(&r));
    assert_eq!(r.motion[0].tip_speed_spread, [1.0, 1.0]);
    let r = verify(&text(&groove(9.0, 75.0, 10.0)), &rod());
    let [low, high] = r.motion[0].tip_speed_spread;
    assert!(
        (low - 1.0).abs() < 1e-9 && (high - 1.0).abs() < 1e-9,
        "{low} {high}"
    );
    // From 9 to 12 mm off the axis while A turns 75°: the tip speeds up along the move.
    let mut b = lead_in(9.0);
    b.push("G93 G1 X45 Z12 A75 F10".to_owned());
    b.push("G94".to_owned());
    let r = verify(&text(&rotary_program(&b)), &rod());
    assert_eq!(r.motion.len(), 1, "{:?}", blocks(&r));
    let m = &r.motion[0];
    let [low, high] = m.tip_speed_spread;
    assert_eq!(low, m.tip_speed_min_mm_min / m.tip_speed_mm_min);
    assert_eq!(high, m.tip_speed_max_mm_min / m.tip_speed_mm_min);
    assert!(low < 1.0 && high > 1.0, "{low} {high}");
}
