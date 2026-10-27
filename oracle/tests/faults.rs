//! Injected faults caught at the correct source line (roadmap M0 exit criteria; oracle.md §4).

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// Part: a 10 × 10 block standing in 20 × 20 stock; the cutter runs along its y = 5 wall.
fn wall_input() -> pathcraft_oracle::VerifyInput {
    input(
        box_mesh(v(5.0, 5.0, -10.0), v(15.0, 15.0, 0.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    )
}

fn wall_program(gouge_y: f64) -> (Vec<String>, String) {
    let bad = "G1 X-4 F1000".to_owned();
    let body = vec![
        "G0 X-4 Y2".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-5 F300".to_owned(),
        "G1 X24 F1000".to_owned(),
        format!("G1 Y{}", f(gouge_y)),
        bad.clone(),
        "G0 Z5".to_owned(),
    ];
    (program(&body), bad)
}

#[test]
fn tangent_wall_pass_has_no_gouge() {
    let (lines, _) = wall_program(2.0);
    let r = verify(&text(&lines), &wall_input());
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    assert!(r.pass, "{:?}", blocks(&r));
}

#[test]
fn feed_move_half_a_millimetre_into_a_wall_is_a_gouge_at_its_line() {
    let (lines, bad) = wall_program(2.5);
    let r = verify(&text(&lines), &wall_input());
    assert!(!r.pass);
    let line = line_of(&lines, &bad);
    let g: Vec<_> = r.with_code(code::GOUGE).collect();
    assert!(!g.is_empty(), "{:?}", blocks(&r));
    // The exact check measures into the wall (0.5 mm); the heightmap compares heights, so its
    // depth is the vertical one from the part top (0) to the cut (-5).
    for (finder, depth) in [("exact", 0.5), ("heightmap", 5.0)] {
        let x = g
            .iter()
            .find(|f| f.detail.as_deref() == Some(finder))
            .unwrap_or_else(|| panic!("no {finder} gouge: {g:?}"));
        assert_eq!(x.line, line, "{finder}");
        assert!(
            (x.value.unwrap() - depth).abs() < 1e-6,
            "{finder}: {:?}",
            x.value
        );
    }
}

#[test]
fn sideways_gouge_of_0_02_into_a_grid_aligned_wall_is_caught_by_the_exact_check() {
    // The wall y = 5 lies on a cell edge; cell centres are at 4.975 and 5.025, so a cutter edge at
    // y = 5.02 contains no centre beyond the wall: the heightmap cannot see it.
    let (lines, bad) = wall_program(2.02);
    let r = verify(&text(&lines), &wall_input());
    assert!(!r.pass);
    let line = line_of(&lines, &bad);
    let g: Vec<_> = r.with_code(code::GOUGE).collect();
    assert!(
        g.iter().all(|f| f.detail.as_deref() == Some("exact")),
        "{g:?}"
    );
    let x = g.first().unwrap();
    assert_eq!(x.line, line);
    assert!((x.value.unwrap() - 0.02).abs() < 1e-6, "{:?}", x.value);
}

#[test]
fn rapid_through_stock_is_rapid_contact_at_its_line() {
    let bad = "G0 X24".to_owned();
    let body = vec![
        "G0 X-4 Y10".to_owned(),
        "G0 Z-2".to_owned(),
        bad.clone(),
        "G0 Z5".to_owned(),
    ];
    let lines = program(&body);
    let part = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0));
    let r = verify(
        &text(&lines),
        &input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0)),
    );
    let rc: Vec<_> = r.with_code(code::RAPID_CONTACT).collect();
    assert_eq!(rc.len(), 1, "{:?}", blocks(&r));
    assert_eq!(rc[0].line, line_of(&lines, &bad));
    assert!((rc[0].value.unwrap() - 2.0).abs() < 1e-6);
    assert!(!r.pass);
}

#[test]
fn rapid_descent_too_close_to_the_stock_is_rapid_clearance() {
    let bad = "G0 Z0.5".to_owned();
    let body = vec!["G0 X10 Y10".to_owned(), bad.clone(), "G0 Z5".to_owned()];
    let lines = program(&body);
    let part = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0));
    let r = verify(
        &text(&lines),
        &input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0)),
    );
    let f: Vec<_> = r.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&lines, &bad));
    assert_eq!(r.count(code::RAPID_CONTACT), 0);
}

#[test]
fn missing_g21_fails_the_preamble_at_the_first_motion() {
    let mut lines = program(&facing(-4.0, 24.0, 0.0, 20.0, -1.0, 4.0));
    lines.retain(|l| l != "G21");
    let r = verify(
        &text(&lines),
        &input(
            box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -1.0)),
            v(0.0, 0.0, -10.0),
            v(20.0, 20.0, 0.0),
        ),
    );
    let p: Vec<_> = r.with_code(code::PREAMBLE).collect();
    assert_eq!(p.len(), 1, "{:?}", blocks(&r));
    assert_eq!(p[0].line, line_of(&lines, "G0 Z5"));
    assert!(p[0].message.contains("units"));
    // Strict reading: W-NOUNITS is a block finding too.
    assert!(
        r.with_code(code::UNSUPPORTED_CONSTRUCT)
            .any(|f| f.detail.as_deref() == Some("W-NOUNITS"))
    );
    assert!(!r.pass);
}

#[test]
fn feed_above_max_cut_is_feed_limit_at_its_line() {
    let mut body = facing(-4.0, 24.0, 0.0, 20.0, -1.0, 4.0);
    let i = body.iter().position(|l| l == "G1 Y4.000").unwrap();
    body[i] = "G1 Y4.000 F4500".to_owned();
    let lines = program(&body);
    let r = verify(
        &text(&lines),
        &input(
            box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -1.0)),
            v(0.0, 0.0, -10.0),
            v(20.0, 20.0, 0.0),
        ),
    );
    let fl: Vec<_> = r.with_code(code::FEED_LIMIT).collect();
    assert!(!fl.is_empty(), "{:?}", blocks(&r));
    let first = fl.iter().map(|f| f.line).min().unwrap();
    assert_eq!(first, line_of(&lines, "G1 Y4.000 F4500"));
    assert!(fl.iter().all(|f| f.value.unwrap() == 4500.0));
    assert!(!r.pass);
}

#[test]
fn an_a_word_on_a_machine_without_a_is_unsupported_axis_mode_at_its_line() {
    let lines = program(&["G0 X1 Y1".to_owned(), "G0 A90".to_owned()]);
    let r = verify(
        &text(&lines),
        &input(
            box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -1.0)),
            v(0.0, 0.0, -10.0),
            v(20.0, 20.0, 0.0),
        ),
    );
    let u: Vec<_> = r.with_code(code::UNSUPPORTED_AXIS_MODE).collect();
    assert_eq!(u.len(), 1, "{:?}", blocks(&r));
    assert_eq!(u[0].line, line_of(&lines, "G0 A90"));
    assert_eq!(u[0].column, 4);
    assert!(!r.pass);
}

#[test]
fn spindle_off_cut_and_rpm_limit() {
    let mut body = facing(-4.0, 24.0, 0.0, 20.0, -1.0, 4.0);
    body.insert(0, "M5".to_owned());
    let lines = program(&body);
    let inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -1.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    let r = verify(&text(&lines), &inp);
    let s: Vec<_> = r.with_code(code::SPINDLE_OFF_CUT).collect();
    assert!(!s.is_empty());
    assert_eq!(
        s.iter().map(|f| f.line).min().unwrap(),
        line_of(&lines, "G1 X24.000 F1000")
    );

    let mut lines = program(&facing(-4.0, 24.0, 0.0, 20.0, -1.0, 4.0));
    let i = lines.iter().position(|l| l == "M3 S18000").unwrap();
    lines[i] = "M3 S30000".to_owned();
    let r = verify(&text(&lines), &inp);
    let f: Vec<_> = r.with_code(code::RPM_LIMIT).collect();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].line, i + 1);
}

#[test]
fn shank_contact_when_cutting_deeper_than_the_flutes() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -40.0), v(20.0, 20.0, -25.0)),
        v(0.0, 0.0, -40.0),
        v(20.0, 20.0, 0.0),
    );
    inp.limits.axes[2].min = Some(-200.0);
    let bad = "G1 X24 F1000".to_owned();
    let lines = program(&[
        "G0 X-4 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-25 F300".to_owned(),
        bad.clone(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let s: Vec<_> = r.with_code(code::SHANK_CONTACT).collect();
    assert_eq!(s.len(), 1, "{:?}", blocks(&r));
    assert_eq!(s[0].line, line_of(&lines, &bad));
    assert!((s[0].value.unwrap() - 5.0).abs() < 1e-6);
}

#[test]
fn ramp_angle_for_a_tool_that_cannot_cut_at_its_centre() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    let t = inp.tools.get_mut(&1).unwrap();
    t.center_cutting = false;
    t.max_ramp_angle = Some(5.0);
    let ok_ramp = "G1 X20 Z-0.5 F300".to_owned(); // atan(0.5/14) ≈ 2.05°
    let plunge = "G1 Z-1.5 F300".to_owned();
    let lines = program(&[
        "G0 X6 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
        ok_ramp.clone(),
        plunge.clone(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let f: Vec<_> = r.with_code(code::RAMP_ANGLE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&lines, &plunge));
    assert_eq!(f[0].value, Some(90.0));
}

#[test]
fn unknown_tool_is_a_block_finding() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.tools.insert(2, flat_tool(2, 3.0));
    let lines = program(&["G0 X-4 Y-4".to_owned()]);
    let r = verify(&text(&lines), &inp);
    assert_eq!(r.count(code::UNKNOWN_TOOL), 1, "{:?}", blocks(&r));
}

#[test]
fn g28_is_a_block_finding_and_its_rapid_is_checked() {
    let inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    // Motion after G28 is an error (the position is unknown), so the program ends right after.
    let mut lines: Vec<String> = PREAMBLE.iter().map(|s| s.to_string()).collect();
    lines.extend([
        "G0 X-4 Y10 Z-2".to_owned(),
        "G28 X24".to_owned(),
        "M5".to_owned(),
        "M30".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    assert!(
        r.with_code(code::UNSUPPORTED_CONSTRUCT)
            .any(|f| f.detail.as_deref() == Some("W-G28")),
        "{:?}",
        blocks(&r)
    );
    let rc: Vec<_> = r.with_code(code::RAPID_CONTACT).collect();
    assert!(
        rc.iter().any(|f| f.line == line_of(&lines, "G28 X24")),
        "{rc:?}"
    );
}

#[test]
fn envelope_and_span_checks() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.limits.axes[0].max = Some(20.0);
    let lines = program(&["G0 X30 Y-4".to_owned()]);
    let r = verify(&text(&lines), &inp);
    let e: Vec<_> = r.with_code(code::ENVELOPE).collect();
    // The move and the final retract (still at X30) are both outside.
    assert_eq!(e.len(), 2, "{:?}", blocks(&r));
    assert_eq!(
        e.iter().map(|f| f.line).min(),
        Some(line_of(&lines, "G0 X30 Y-4"))
    );

    inp.limits.wcs_origin = None;
    inp.limits.axes[0].min = Some(0.0);
    inp.limits.axes[0].max = Some(25.0);
    let lines = program(&["G0 X-4 Y-4".to_owned(), "G0 X30".to_owned()]);
    let r = verify(&text(&lines), &inp);
    assert_eq!(r.count(code::ENVELOPE_SPAN_ONLY), 1);
    assert_eq!(r.count(code::ENVELOPE), 1, "{:?}", blocks(&r));
}

/// Issue #12: stock heights are f32, so a floor cut at −6.667 is stored as −6.66699982. A
/// retract straight up from it, and a descent stopping exactly 1 mm above it, are within
/// `height_noise_mm` of the limits and pass; real contact and a short descent still fail.
#[test]
fn rapids_at_non_binary_depths_clear_f32_noise() {
    let part = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0));
    let inp = input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    let floor = |extra: Vec<String>| {
        let mut b = vec![
            "G0 X5 Y10".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-6.667 F300".to_owned(),
            "G1 X15 F1000".to_owned(),
        ];
        b.extend(extra);
        program(&b)
    };
    let good = floor(vec![
        "G0 Z5".to_owned(),
        "G0 X10 Y10".to_owned(),
        "G0 Z-5.667".to_owned(),
        "G1 Z-6.667 F300".to_owned(),
        "G1 X5 F1000".to_owned(),
    ]);
    let r = verify(&text(&good), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::RAPID_CONTACT), 0);
    assert_eq!(r.count(code::RAPID_CLEARANCE), 0);
    // A rapid 0.002 mm into the floor is contact (and so is the retract that follows it, from
    // the same depth).
    let bad = "G0 X5".to_owned();
    let lines = floor(vec!["G1 Z-6.669 F300".to_owned(), bad.clone()]);
    let r = verify(&text(&lines), &inp);
    let rc: Vec<_> = r.with_code(code::RAPID_CONTACT).collect();
    assert!(!rc.is_empty(), "{:?}", blocks(&r));
    assert_eq!(rc[0].line, line_of(&lines, &bad));
    assert!((rc[0].value.unwrap() - 0.002).abs() < 1e-5);
    // A descent stopping 0.99 mm above the floor is too close.
    let bad = "G0 Z-5.677".to_owned();
    let lines = floor(vec![
        "G0 Z5".to_owned(),
        "G0 X10 Y10".to_owned(),
        bad.clone(),
    ]);
    let r = verify(&text(&lines), &inp);
    let f: Vec<_> = r.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&lines, &bad));
}

/// Issue #13: along a wall that does not run with the grid, posting at 0.001 mm resolution puts
/// the cut a fraction of a micrometre into the part, and a cell centre in that sliver used to
/// read as a full-depth heightmap gouge. Within `tol.gouge` of the surface it is no gouge; a
/// cut 0.05 mm too close still is, in both finders.
#[test]
fn a_sub_micron_overcut_at_a_slanted_wall_is_no_gouge() {
    for deg in [7.0, 23.0, 41.0] {
        let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
        let rot = move |x: f64, y: f64| {
            let (dx, dy) = (x - 25.0, y - 10.0);
            (25.0 + c * dx - s * dy, 10.0 + s * dx + c * dy)
        };
        let part = map_mesh(&box_mesh(v(5.0, 5.0, -10.0), v(45.0, 15.0, 0.0)), rot);
        let inp = input(part, v(-10.0, -10.0, -10.0), v(60.0, 30.0, 0.0));
        // The 6 mm cutter's edge at y = tool centre + 3; the wall is y = 5.
        for (y, gouge) in [("2.0004", false), ("2.05", true)] {
            let body = vec![
                format!("G0 X-4 Y{y}"),
                "G0 Z1".to_owned(),
                "G1 Z-5 F300".to_owned(),
                "G1 X54 F1000".to_owned(),
                "G0 Z5".to_owned(),
            ];
            let lines = map_program(&program(&body), (0.0, 0.0), rot);
            let r = verify(&text(&lines), &inp);
            if gouge {
                assert!(!r.pass, "{deg}°");
                for finder in ["exact", "heightmap"] {
                    assert!(
                        r.with_code(code::GOUGE)
                            .any(|f| f.detail.as_deref() == Some(finder)),
                        "{deg}°: no {finder} gouge: {:?}",
                        blocks(&r)
                    );
                }
            } else {
                assert_eq!(r.count(code::GOUGE), 0, "{deg}°: {:?}", blocks(&r));
                assert!(r.pass, "{deg}°: {:?}", blocks(&r));
            }
        }
    }
}

#[test]
fn g61_passes_where_documented_as_exact_path_and_g64_never_does() {
    let lines = |pc: &str| {
        let mut l = program(&facing(-4.0, 24.0, -4.0, 24.0, -1.0, 5.0));
        l.insert(5, pc.to_owned());
        l
    };
    let part = || box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0));
    let mut ngc = input(part(), v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    ngc.dialect = pathcraft_gcode::Profile::rs274ngc();
    // LinuxCNC (RS274NGC): G61 is exact path (D29).
    let r = verify(&text(&lines("G61")), &ngc);
    assert!(r.pass, "{:?}", blocks(&r));
    for pc in ["G64", "G64 P0.01", "G61.1"] {
        let l = lines(pc);
        let r = verify(&text(&l), &ngc);
        let u: Vec<_> = r.with_code(code::UNSUPPORTED_CONSTRUCT).collect();
        assert_eq!(u.len(), 1, "{pc}: {:?}", blocks(&r));
        assert_eq!(u[0].line, line_of(&l, pc));
    }
    // GRBL accepts G61, but its meaning there is not verified: still a block finding.
    let grbl = input(part(), v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    let l = lines("G61");
    let r = verify(&text(&l), &grbl);
    assert_eq!(r.count(code::UNSUPPORTED_CONSTRUCT), 1, "{:?}", blocks(&r));
    assert!(!r.pass);
}
