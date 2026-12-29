//! Closed-form cases of the cycle-time estimate, its error paths and a corpus regression value.

use super::*;
use pathcraft_gcode::Profile;
use serde_json::json;

/// X and Y 6000 mm/min (100 mm/s) at 100 mm/s², Z 600 mm/min (10 mm/s) at 50 mm/s², rapids at
/// most 5000 mm/min.
fn limits() -> Limits {
    let xy = AxisRate {
        max_feed: 6000.0,
        max_accel: 100.0,
    };
    Limits {
        axes: [
            Some(xy),
            Some(xy),
            Some(AxisRate {
                max_feed: 600.0,
                max_accel: 50.0,
            }),
        ],
        rotary: [None; 3],
        rapid: 5000.0,
        corner_tolerance: DEFAULT_CORNER_TOLERANCE_MM,
    }
}

fn events(text: &str, machine: &gcode::Machine) -> Vec<Event> {
    gcode::read(
        text.as_bytes(),
        &Profile::rs274ngc().lenient(),
        machine,
        &gcode::Limits::default(),
    )
    .unwrap()
    .events
}

/// The estimator after one file, its sums unrounded.
fn run_with(text: &str, l: &Limits, spans: &[OpLines]) -> Result<Estimator, EstimateError> {
    let mut e = Estimator::new(l, spans)?;
    e.file(
        0,
        "t.nc",
        &events(text, &gcode::Machine::three_axis(Vec3::ZERO)),
    )?;
    e.flush();
    Ok(e)
}

fn run(text: &str) -> Estimator {
    run_with(text, &limits(), &[]).unwrap()
}

fn close(got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-9 * want.abs().max(1.0),
        "got {got}, want {want}"
    );
}

#[test]
fn a_long_move_reaches_its_feed() {
    // t = L/v + v/a: accelerating to v and back down costs v/a over the cruise time.
    let e = run("G1 X1000 F3000");
    close(e.cutting, 1000.0 / 50.0 + 50.0 / 100.0);
    assert_eq!(e.rapid, 0.0);
}

#[test]
fn a_short_move_never_reaches_its_feed() {
    // Triangular: t = 2·sqrt(L/a) while sqrt(a·L) = 10 mm/s stays below the 50 mm/s feed.
    let e = run("G1 X1 F3000");
    close(e.cutting, 2.0 * (1.0_f64 / 100.0).sqrt());
}

#[test]
fn collinear_moves_do_not_slow_down() {
    let one = run("G1 X1000 F3000").cutting;
    let two = run("G1 X500 F3000\nG1 X1000").cutting;
    let many = run("G1 X100 F3000\nX250\nX400\nX700\nX1000").cutting;
    close(two, one);
    close(many, one);
}

#[test]
fn a_right_angle_slows_to_its_corner_speed() {
    // The corner arc within 0.01 mm: s = c = √2/2, r = δ·c·(1 + c)/s², along the normal
    // (−1, 1)/√2 both axes allow 100·√2 mm/s².
    let (s, c) = (0.5_f64.sqrt(), 0.5_f64.sqrt());
    let r = 0.01 * c * (1.0 + c) / (s * s);
    let vj = (100.0 / s * r).sqrt();
    let (v, a, l) = (50.0, 100.0, 500.0);
    // Each leg: 0 → v → vj (or vj → v → 0), same time.
    let leg = (v - 0.0) / a + (v - vj) / a + (l - (2.0 * v * v - vj * vj) / (2.0 * a)) / v;
    let e = run("G1 X500 F3000\nG1 Y500");
    close(e.cutting, 2.0 * leg);
    // Slower than going straight on, faster than stopping.
    let straight = 1000.0 / v + v / a;
    let stopped = 2.0 * (l / v + v / a);
    assert!(e.cutting > straight && e.cutting < stopped);
    // G61 (exact path) stops at the corner; G61.1 (exact stop) after every move, even
    // collinear ones.
    close(run("G61\nG1 X500 F3000\nG1 Y500").cutting, stopped);
    close(run("G61.1\nG1 X500 F3000\nG1 X1000").cutting, stopped);
    // A G64 P tolerance replaces the default.
    let wide = run("G64 P0.5\nG1 X500 F3000\nG1 Y500").cutting;
    assert!(wide < e.cutting && wide > straight);
}

#[test]
fn a_reversal_stops() {
    let e = run("G1 X500 F3000\nG1 X0");
    close(e.cutting, 2.0 * (500.0 / 50.0 + 50.0 / 100.0));
}

#[test]
fn an_arc_is_limited_by_its_centripetal_acceleration() {
    // A full circle of radius 10 at 100 mm/s: v²/r ≤ a caps it at sqrt(100·10).
    let e = run("G0 X10\nG2 X10 Y0 I-10 J0 F6000");
    let (l, v) = (2.0 * PI * 10.0, (100.0_f64 * 10.0).sqrt());
    close(e.cutting, l / v + v / 100.0);
    // A slow feed is below the limit.
    let slow = run("G0 X10\nG3 X10 Y0 I-10 J0 F600");
    close(slow.cutting, l / 10.0 + 10.0 / 100.0);
    // A half circle has half the length.
    let half = run("G0 X10\nG3 X-10 Y0 I-10 J0 F600");
    close(half.cutting, l / 20.0 + 10.0 / 100.0);
}

#[test]
fn a_helix_counts_its_rise() {
    // One turn of radius 10 rising 1 mm (G17, Z along the axis), slow enough for every limit.
    let e = run("G0 X10\nG3 X10 Y0 Z1 I-10 J0 F600");
    let l = ((2.0 * PI * 10.0) * (2.0 * PI * 10.0) + 1.0).sqrt();
    // X's largest share of the tangent is r / |T| = 2π·10 / l, so the move may accelerate a
    // little faster than X alone.
    close(e.cutting, l / 10.0 + 10.0 / (100.0 * l / (2.0 * PI * 10.0)));
    // Two extra turns (P3) triple the sweep.
    let p = run("G0 X10\nG3 X10 Y0 Z1 I-10 J0 P3 F600");
    let l3 = ((6.0 * PI * 10.0) * (6.0 * PI * 10.0) + 1.0).sqrt();
    close(
        p.cutting,
        l3 / 10.0 + 10.0 / (100.0 * l3 / (6.0 * PI * 10.0)),
    );
}

#[test]
fn an_arc_in_a_slow_plane_takes_the_slow_axis() {
    // G18 (ZX plane) full circle: Z allows 10 mm/s along the tangent's largest Z share (1), and
    // the radial direction's Z share is 1 too, so a ≤ 50 mm/s² for the centripetal limit
    // sqrt(50·10) > 10.
    let e = run("G18\nG0 X10\nG2 X10 Z0 I-10 K0 F6000");
    let l = 2.0 * PI * 10.0;
    close(e.cutting, l / 10.0 + 10.0 / 50.0);
}

#[test]
fn many_short_moves_along_a_circle_approach_the_arc() {
    // A 720-gon of radius 10 at 100 mm/s: the corners cap the speed near sqrt(a·R), as the
    // arc's centripetal limit does.
    let n = 720;
    let mut text = String::from("G0 X10\nG1 F6000\n");
    for k in 1..=n {
        let t = 2.0 * PI * f64::from(k) / f64::from(n);
        text.push_str(&format!(
            "G1 X{:.6} Y{:.6}\n",
            10.0 * m::cos(t),
            10.0 * m::sin(t)
        ));
    }
    let polygon = run(&text).cutting;
    let arc = run("G0 X10\nG2 X10 Y0 I-10 J0 F6000").cutting;
    assert!((polygon - arc).abs() < 0.05 * arc, "{polygon} vs {arc}");
}

#[test]
fn an_axis_limited_diagonal() {
    // (1, 0, −1)/√2: Z allows 10·√2 mm/s and 50·√2 mm/s², below the programmed 100 mm/s.
    let e = run("G1 X100 Z-100 F6000");
    let (l, v, a) = (
        100.0 * 2.0_f64.sqrt(),
        10.0 * 2.0_f64.sqrt(),
        50.0 * 2.0_f64.sqrt(),
    );
    close(e.cutting, l / v + v / a);
}

#[test]
fn rapids_run_at_the_axes_limits_capped_by_the_rapid_estimate() {
    // X allows 100 mm/s; the rapid estimate caps it at 5000/60.
    let v = 5000.0 / 60.0;
    let e = run("G0 X300");
    close(e.rapid, 300.0 / v + v / 100.0);
    assert_eq!(e.cutting, 0.0);
    // Along Z the axis is slower than the cap.
    let z = run("G0 Z-100");
    close(z.rapid, 100.0 / 10.0 + 10.0 / 50.0);
    // A rapid estimate above the axes changes nothing.
    let mut fast = limits();
    fast.rapid = 1e6;
    let e = run_with("G0 X300", &fast, &[]).unwrap();
    close(e.rapid, 300.0 / 100.0 + 100.0 / 100.0);
}

#[test]
fn a_change_between_rapid_and_feed_is_a_stop() {
    let e = run("G1 X100 F6000\nG0 X200\nG1 X300");
    close(e.cutting, 2.0 * (100.0 / 100.0 + 100.0 / 100.0));
    let v = 5000.0 / 60.0;
    close(e.rapid, 100.0 / v + v / 100.0);
}

#[test]
fn m_codes_stop_and_dwells_add_their_time() {
    let one = run("G1 X1000 F3000").cutting;
    let e = run("G1 X500 F3000\nM8\nG1 X1000");
    close(e.cutting, 2.0 * (500.0 / 50.0 + 50.0 / 100.0));
    assert!(e.cutting > one);
    let d = run("G4 P2.5\nG1 X1000 F3000\nG4 P0.5");
    close(d.dwell, 3.0);
    close(d.cutting, one);
}

#[test]
fn inverse_time_feed() {
    // G93 F6: the 100 mm move is commanded to take 10 s, so 10 mm/s.
    let e = run("G93\nG1 X100 F6");
    close(e.cutting, 100.0 / 10.0 + 10.0 / 100.0);
}

#[test]
fn tool_changes_and_pauses_are_counted_not_timed() {
    let e = run("T2 M6\nG1 X10 F600\nM0\nG1 X20\nM1");
    assert_eq!((e.tool_changes, e.pauses), (1, 2));
    let t = e.finish();
    close(t.total_s, t.cutting_s + t.rapid_s + t.dwell_s);
}

#[test]
fn time_goes_to_the_operation_that_wrote_the_line() {
    let spans = [
        OpLines {
            op: "a".into(),
            file: 0,
            first: 2,
            last: 2,
        },
        OpLines {
            op: "b".into(),
            file: 0,
            first: 3,
            last: 4,
        },
    ];
    let text = "G4 P1\nG1 X100 F6000\nG0 X200\nG4 P2\nG0 X0";
    let t = run_with(text, &limits(), &spans).unwrap().finish();
    let names: Vec<&str> = t.ops.iter().map(|o| o.op.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    let v = 5000.0 / 60.0;
    let rapid = |l: f64| l / v + v / 100.0;
    assert!((t.ops[0].seconds - 2.0).abs() < 1e-3);
    assert!((t.ops[1].seconds - (rapid(100.0) + 2.0)).abs() < 1e-3);
    assert!((t.other_s.unwrap() - (1.0 + rapid(200.0))).abs() < 1e-3);
    // Without spans there is no split by operation.
    let t = run_with(text, &limits(), &[]).unwrap().finish();
    assert!(t.ops.is_empty() && t.other_s.is_none());
    let v = serde_json::to_value(&t).unwrap();
    assert!(v.get("ops").is_none() && v.get("other_s").is_none());
    assert_eq!(v["model"]["corner_tolerance_mm"], json!(0.01));
}

#[test]
fn every_file_after_the_first_is_a_tool_change() {
    let mut e = Estimator::new(&limits(), &[]).unwrap();
    let m = gcode::Machine::three_axis(Vec3::ZERO);
    for i in 0..3 {
        e.file(i, "f", &events("G1 X10 F600", &m)).unwrap();
    }
    let t = e.finish();
    assert_eq!(t.tool_changes, 2);
    // Each file starts at the program start: 10 mm at 10 mm/s, three times.
    close(t.cutting_s, 3.0 * (10.0 / 10.0 + 10.0 / 100.0));
}

#[test]
fn a_machine_without_a_limit_has_no_estimate() {
    let mut l = limits();
    l.axes[2] = None;
    let e = run_with("G1 X1 F100", &l, &[]).err().unwrap();
    assert_eq!(e.code, code::INVALID_JOB);
    assert!(e.message.contains("axis Z"), "{}", e.message);
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        let mut l = limits();
        l.axes[0] = Some(AxisRate {
            max_feed: 6000.0,
            max_accel: bad,
        });
        assert_eq!(run_with("", &l, &[]).err().unwrap().code, code::INVALID_JOB);
        let mut l = limits();
        l.rapid = bad;
        assert_eq!(run_with("", &l, &[]).err().unwrap().code, code::INVALID_JOB);
    }
    let mut l = limits();
    l.corner_tolerance = f64::NAN;
    assert_eq!(
        run_with("", &l, &[]).err().unwrap().code,
        code::INVALID_PARAMS
    );
}

/// A machine with an A axis, starting at A = 0.
fn four_axis() -> gcode::Machine {
    gcode::Machine {
        start: Joints {
            xyz: Vec3::ZERO,
            a: Some(0.0),
            b: None,
            c: None,
        },
        wcs_origin: None,
    }
}

/// [`limits`] with A at 7200 deg/min (120 deg/s) and 1440 deg/s².
fn limits_a() -> Limits {
    let mut l = limits();
    l.rotary[0] = Some(AxisRate {
        max_feed: 7200.0,
        max_accel: 1440.0,
    });
    l
}

fn run_a(text: &str) -> Result<Estimator, EstimateError> {
    let mut e = Estimator::new(&limits_a(), &[])?;
    e.file(0, "r.nc", &events(text, &four_axis()))?;
    e.flush();
    Ok(e)
}

#[test]
fn an_index_rotation_is_a_trapezoid_in_degrees() {
    // 90° at 120 deg/s and 1440 deg/s²: t = 90/120 + 120/1440, as a linear move of 90 mm.
    let e = run_a("G0 A90").unwrap();
    close(e.rapid, 90.0 / 120.0 + 120.0 / 1440.0);
    assert_eq!(e.cutting, 0.0);
    // Backwards takes as long.
    let back = run_a("G0 A90\nG0 A0").unwrap();
    close(back.rapid, 2.0 * (90.0 / 120.0 + 120.0 / 1440.0));
}

#[test]
fn a_small_index_rotation_never_reaches_the_rate() {
    // 1°: the peak sqrt(1440 · 1) ≈ 37.9 deg/s stays below 120 deg/s, t = 2·sqrt(1/1440).
    let e = run_a("G0 A1").unwrap();
    close(e.rapid, 2.0 * (1.0_f64 / 1440.0).sqrt());
}

#[test]
fn a_rapid_that_moves_and_turns_takes_its_slowest_joints_time() {
    // X 100 mm under the 5000 mm/min rapid cap (83.3 mm/s, 100 mm/s²) and A 10° (120 deg/s,
    // 1440 deg/s²): X needs longer on both counts, so the move is X's trapezoid, at rest at
    // both ends.
    let e = run_a("G0 X100 A10").unwrap();
    let v = 5000.0 / 60.0;
    close(e.rapid, 100.0 / v + v / 100.0);
    // A rapid of X alone around it does not blend with it: three moves from rest to rest.
    let three = run_a("G0 X10\nG0 X110 A10\nG0 X120").unwrap().rapid;
    let one = |l: f64| run(&format!("G0 X{l}")).rapid;
    close(three, one(10.0) + e.rapid + one(10.0));
}

#[test]
fn a_feed_move_that_turns_a_rotary_axis_in_units_per_minute_is_unsupported() {
    let err = run_a("G0 X1\nG1 X2 A90 F600").err().unwrap();
    assert_eq!(err.code, code::UNSUPPORTED_AXIS_MODE);
    assert_eq!((err.file.as_deref(), err.line), (Some("r.nc"), Some(2)));
    let d = err.diagnostic();
    assert_eq!(d.severity, Severity::Warning);
    assert!(d.message.starts_with("no cycle-time estimate: "));
    assert!(matches!(
        d.location,
        Some(Location::File { line: Some(2), .. })
    ));
    // A held rotary axis is fine.
    run_a("G1 X10 A0 F600").unwrap();
}

/// "Rotary feeds": an inverse-time move takes 1/F minutes plus its ramps, in the share of the
/// move done.
#[test]
fn an_inverse_time_turn_takes_its_minutes() {
    // 90° in 2 minutes: 0.75 deg/s, reached at 1440 deg/s².
    let e = run_a("G93\nG1 A90 F0.5").unwrap();
    close(e.cutting, 120.0 + 0.75 / 1440.0);
    assert_eq!(e.rapid, 0.0);
    // X 100 mm and A 10° in 10 s: X runs at 10 mm/s and is the joint that accelerates
    // slowest in the share of the move (100 mm/s² over 100 mm against 1440 deg/s² over 10°).
    let e = run_a("G93\nG1 X100 A10 F6").unwrap();
    close(e.cutting, 10.0 + 0.1 / 1.0);
}

#[test]
fn an_inverse_time_turn_is_capped_by_the_joints_rate() {
    // 90° asked for in 0.1 s: A runs at its 120 deg/s, as the index rotation does.
    let e = run_a("G93\nG1 A90 F600").unwrap();
    close(e.cutting, 90.0 / 120.0 + 120.0 / 1440.0);
    // With X along, X's 100 mm/s over 1000 mm is the slower limit: 10 s and its ramp.
    let e = run_a("G93\nG1 X1000 A10 F600").unwrap();
    close(e.cutting, 10.0 + 100.0 / 100.0);
}

#[test]
fn turning_feed_moves_in_one_joint_space_line_do_not_stop_between() {
    // Two halves of one joint-space line take what the whole takes.
    let whole = run_a("G93\nG1 X20 A20 F3").unwrap().cutting;
    let halves = run_a("G93\nG1 X10 A10 F6\nG1 X20 A20 F6").unwrap().cutting;
    close(halves, whole);
    close(whole, 20.0 + 0.05 / 5.0);
    // In exact-stop mode each half stops.
    let stopped = run_a("G61.1\nG93\nG1 X10 A10 F6\nG1 X20 A20 F6")
        .unwrap()
        .cutting;
    close(stopped, 2.0 * (10.0 + 0.1 / 10.0));
}

#[test]
fn a_turn_back_and_a_meeting_with_a_linear_feed_stop() {
    let one = run_a("G93\nG1 A10 F6").unwrap().cutting;
    close(one, 10.0 + 1.0 / 1440.0);
    // Back the way it came: the joint stops between.
    let back = run_a("G93\nG1 A10 F6\nG1 A0 F6").unwrap().cutting;
    close(back, 2.0 * one);
    // A linear feed before it ends at rest, and the turn starts from rest.
    let linear = run("G1 X10 F600").cutting;
    let both = run_a("G1 X10 F600\nG93\nG1 X10 A10 F6").unwrap().cutting;
    close(both, linear + one);
}

#[test]
fn a_turning_feed_move_without_the_axis_limits_is_an_error() {
    let mut e = Estimator::new(&limits(), &[]).unwrap();
    let err = e
        .file(0, "r.nc", &events("G93\nG1 X1 A90 F6", &four_axis()))
        .err()
        .unwrap();
    assert_eq!(err.code, code::INVALID_JOB);
    assert!(err.message.contains("axis A"), "{}", err.message);
    assert_eq!(err.line, Some(2));
}

#[test]
fn a_rotary_rapid_without_the_axis_limits_is_an_error() {
    let mut e = Estimator::new(&limits(), &[]).unwrap();
    let err = e
        .file(0, "r.nc", &events("G0 A90", &four_axis()))
        .err()
        .unwrap();
    assert_eq!(err.code, code::INVALID_JOB);
    assert!(err.message.contains("axis A"), "{}", err.message);
    let mut bad = limits_a();
    bad.rotary[0] = Some(AxisRate {
        max_feed: 0.0,
        max_accel: 1440.0,
    });
    assert_eq!(
        Estimator::new(&bad, &[]).err().unwrap().code,
        code::INVALID_JOB
    );
}

#[test]
fn unknown_targets_and_feed_per_revolution_are_unsupported() {
    let e = run_with("G28", &limits(), &[]).err().unwrap();
    assert_eq!((e.code, e.line), (code::UNSUPPORTED, Some(1)));
    let e = run_with("M3 S1000\nG95\nG1 X10 F0.1", &limits(), &[])
        .err()
        .unwrap();
    assert_eq!((e.code, e.line), (code::UNSUPPORTED, Some(3)));
}

#[test]
fn hostile_numbers_never_panic() {
    // Huge but finite coordinates and feeds, zero-length moves and arcs back to the start.
    for text in [
        "G1 X99999999 Y-99999999 F99999999",
        "G1 X0 F100\nG1 X0\nG1 X0",
        "G0 X0.0000000001\nG1 X0.0000000002 F1",
        "G0 X10\nG2 X10 Y0 I-10 J0 P10000 F0.0001",
        "G1 X1 F0.0000000001",
    ] {
        if let Ok(e) = run_with(text, &limits(), &[]) {
            assert!(e.finish().total_s.is_finite(), "{text}");
        }
    }
    assert!(max_abs_harmonic(0.0, 0.0, -2.0, 1.0) == 2.0);
    assert!(profile_time(1.0, 1.0, 1.0, 5.0, 5.0).is_finite());
}

#[test]
fn a_reader_error_is_the_readers_code_at_its_line() {
    let file = ProgramFile {
        name: "bad.nc".into(),
        text: b"G21 G90 G17\nG1 X10\n".to_vec(),
        tool: None,
    };
    let job = corpus_job("01-block");
    let e = estimate_files(&[file], &job.0, &job.1, &[]).err().unwrap();
    assert_eq!(e.code, gcode::code::E_FEED);
    assert_eq!((e.file.as_deref(), e.line), (Some("bad.nc"), Some(2)));
}

/// The oracle's input and the machine's limits of a corpus job, through `gcode.verify`'s path.
fn corpus_job(name: &str) -> (VerifyInput, Limits) {
    let ctx = crate::corpus_tests::ctx();
    let loaded = crate::load::load_job(
        &ctx,
        &crate::load::JobSource {
            path: Some(format!("corpus/{name}/job.json")),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let mut diagnostics = Vec::new();
    let parts = crate::pipeline::load_parts(&ctx, &loaded, &mut diagnostics).unwrap();
    let context = crate::pipeline::setup_context(&loaded, None, 0, &parts).unwrap();
    let machine = crate::pipeline::machine(&ctx, &loaded).unwrap();
    let start = crate::pipeline::start_pose(&context);
    let (input, _) =
        crate::pipeline::verify_input(&loaded, machine, 0, &context, &parts, start).unwrap();
    (input, Limits::of_machine(machine))
}

/// A corpus program's estimate through `job.run`, stable as a regression value: the
/// 05-two-tools job (split files on the GRBL router) and the 16-linuxcnc-plate job (G61, every
/// corner a stop).
#[test]
fn corpus_estimates_are_stable() {
    let mut want = serde_json::Map::new();
    let mut got = serde_json::Map::new();
    for (name, expected) in [
        (
            "05-two-tools",
            json!({ "total_s": 408.546, "cutting_s": 396.773, "rapid_s": 5.773, "dwell_s": 6.0, "tool_changes": 1 }),
        ),
        (
            "16-linuxcnc-plate",
            json!({ "total_s": 108.818, "cutting_s": 101.496, "rapid_s": 4.322, "dwell_s": 3.0, "tool_changes": 0 }),
        ),
    ] {
        let mut ctx = crate::corpus_tests::ctx();
        let v = crate::Registry::new()
            .invoke(
                &mut ctx,
                "job.run",
                json!({ "path": format!("corpus/{name}/job.json") }),
            )
            .unwrap();
        let t = &v["value"]["cycle_time"];
        // The sum of the operations and the rest is the total.
        let ops: f64 = t["ops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["seconds"].as_f64().unwrap())
            .sum::<f64>()
            + t["other_s"].as_f64().unwrap();
        assert!((ops - t["total_s"].as_f64().unwrap()).abs() < 0.01, "{t}");
        let keys = ["total_s", "cutting_s", "rapid_s", "dwell_s", "tool_changes"];
        got.insert(
            name.into(),
            json!(
                keys.iter()
                    .map(|k| (k.to_string(), t[k].clone()))
                    .collect::<serde_json::Map<_, _>>()
            ),
        );
        want.insert(name.into(), expected);
    }
    assert_eq!(
        serde_json::Value::Object(got),
        serde_json::Value::Object(want)
    );
}

/// `gcode.verify` returns the estimate beside the report, also for files that fail; per
/// operation when the files are the job's own program (M4.1), as the golden of its job is.
#[test]
fn gcode_verify_returns_the_estimate() {
    let mut ctx = crate::corpus_tests::ctx();
    let v = crate::Registry::new()
        .invoke(
            &mut ctx,
            "gcode.verify",
            json!({
                "gcode": ["tests/golden/01-block/expected.nc"],
                "path": "corpus/01-block/job.json",
            }),
        )
        .unwrap();
    assert_eq!(v["value"]["pass"], json!(true));
    let t = &v["value"]["cycle_time"];
    assert!(t["total_s"].as_f64().unwrap() > 0.0, "{t}");
    let ops = t["ops"].as_array().unwrap();
    assert_eq!((ops.len(), &ops[0]["op"]), (1, &json!("op-1")), "{t}");
    assert!(v["value"]["report"].get("cycle_time").is_none());
}

/// M2e.3: each event's time, for playback: a move's profile time, a dwell's seconds, nothing for
/// the rest; together the unrounded total.
#[test]
fn each_event_has_its_share_of_the_total() {
    let text = "G0 X10\nG1 X20 F600\nG4 P2\nM5\nG1 X30 F600";
    let events = events(text, &gcode::Machine::three_axis(Vec3::ZERO));
    let (total, times) = estimate_events(&[("t.nc", &events[..])], &limits()).unwrap();
    assert_eq!(times.len(), 1);
    assert_eq!(times[0].len(), events.len());
    let one = run(text);
    let sum: f64 = times[0].iter().sum();
    close(sum, one.cutting + one.rapid + one.dwell);
    assert!((sum - total.total_s).abs() <= 5e-4);
    let kinds: Vec<f64> = events
        .iter()
        .zip(&times[0])
        .filter(|(e, _)| matches!(e.kind, EventKind::Rapid { .. }))
        .map(|(_, t)| *t)
        .collect();
    close(kinds.iter().sum(), one.rapid);
    for (e, t) in events.iter().zip(&times[0]) {
        match e.kind {
            EventKind::Dwell { seconds } => close(*t, seconds),
            EventKind::Rapid { .. } | EventKind::Linear { .. } => assert!(*t > 0.0),
            _ => assert_eq!(*t, 0.0),
        }
    }
    // An event without an estimate is an error, as for the whole estimate.
    let g95 = gcode::read(
        b"M3 S1000\nG95\nG1 X10 F0.1",
        &Profile::rs274ngc().lenient(),
        &gcode::Machine::three_axis(Vec3::ZERO),
        &gcode::Limits::default(),
    )
    .unwrap()
    .events;
    assert!(estimate_events(&[("t.nc", &g95[..])], &limits()).is_err());
}
