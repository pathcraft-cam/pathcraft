//! A projected laser line's focus against its surface (roadmap M2m.7, oracle.md §2b item 6,
//! D159): a ruler with two 16° slopes and a flat top between them, tick marks and a long line
//! projected onto it. A correct program passes; the focus 2 mm high, 2 mm low, one mark off,
//! a chord across a slope break, a burn over no surface and focus data that do not fit the
//! drawing are each reported.

mod common;
use common::*;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::FocusInput;
use pathcraft_oracle::FocusLine;
use pathcraft_oracle::FocusSurface;
use pathcraft_oracle::LaserInput;
use pathcraft_oracle::LaserLine;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_laser;
use pathcraft_oracle::verify_laser_focus;
use pathcraft_tool::Laser;

/// The ruler's slope (16°) rises from x = 0 to x = 30 and falls from x = 70 to x = 100; the
/// top between is at z = 0, the bottom at z = −15, the width 0 to 20 in y.
fn slope() -> f64 {
    m::tan(m::deg_to_rad(16.0))
}

/// The ruler's top at `x`.
fn surface(x: f64) -> f64 {
    if x < 30.0 {
        -(30.0 - x) * slope()
    } else if x > 70.0 {
        -(x - 70.0) * slope()
    } else {
        0.0
    }
}

/// The ruler as a closed mesh: its profile in XZ extruded along y, outward normals.
fn ruler() -> Mesh {
    let zs = surface(0.0);
    let prof = [
        (0.0, -15.0),
        (100.0, -15.0),
        (100.0, zs),
        (70.0, 0.0),
        (30.0, 0.0),
        (0.0, zs),
    ];
    let mut verts = Vec::new();
    for y in [0.0, 20.0] {
        verts.extend(prof.iter().map(|&(x, z)| v(x, y, z)));
    }
    let mut tris = Vec::new();
    for i in 1..5u32 {
        tris.push([0, i, i + 1]); // front, y = 0
        tris.push([6, 6 + i + 1, 6 + i]); // back, y = 20
    }
    for i in 0..6u32 {
        let j = (i + 1) % 6;
        tris.push([i, 6 + j, j]);
        tris.push([i, 6 + i, 6 + j]);
    }
    Mesh::new(verts, tris).unwrap()
}

fn setup() -> VerifyInput {
    let mut inp = input(ruler(), v(0.0, 0.0, -15.0), v(100.0, 20.0, 0.0));
    inp.tools.clear();
    inp
}

fn p2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// The tick marks' x: on the left slope, the top and the right slope.
const TICKS: [f64; 9] = [10.0, 20.0, 25.0, 40.0, 50.0, 60.0, 75.0, 80.0, 90.0];

/// Ticks from y = 2 to y = 8; the long line at y = 15 from x = 5 to x = 95, over both slope
/// breaks; a flat line (not projected) at y = 50, off the ruler.
fn laser() -> LaserInput {
    let mut lines: Vec<LaserLine> = TICKS
        .iter()
        .map(|&x| LaserLine {
            points: vec![p2(x, 2.0), p2(x, 8.0)],
            closed: false,
        })
        .collect();
    lines.push(LaserLine {
        points: vec![
            p2(5.0, 15.0),
            p2(30.0, 15.0),
            p2(70.0, 15.0),
            p2(95.0, 15.0),
        ],
        closed: false,
    });
    lines.push(LaserLine {
        points: vec![p2(10.0, 50.0), p2(40.0, 50.0)],
        closed: false,
    });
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
        lines,
        fills: vec![],
    }
}

/// Every line but the last projected onto the ruler, 0.5 mm focus tolerance, one pass.
fn focus() -> FocusInput {
    FocusInput {
        surfaces: vec![FocusSurface {
            name: "ruler".to_owned(),
            mesh: ruler(),
        }],
        lines: (0..=TICKS.len())
            .map(|line| FocusLine {
                line,
                surface: 0,
                tolerance: 0.5,
                passes: 1,
                focus_step: 0.0,
            })
            .collect(),
    }
}

/// The program: each tick at the surface (raised `dz` and, for tick `mark`, `mark_dz` more),
/// then the long line along the surface over the slope breaks, then the flat line at z = 0.
fn program(dz: f64, mark: Option<(usize, f64)>) -> Vec<String> {
    let mut b: Vec<String> = ["(PathCraft focus test)", "G21", "G17 G90 G91.1 G94", "G54"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    b.extend(["G0 Z5".to_owned(), "M4 S0".to_owned()]);
    for (i, &x) in TICKS.iter().enumerate() {
        let extra = mark.filter(|m| m.0 == i).map_or(0.0, |m| m.1);
        let z = surface(x) + dz + extra;
        b.push(format!("G0 X{} Y2", f(x)));
        b.push(format!("G0 Z{}", f(z)));
        b.push(tick_line(i, z));
        b.push("G1 S0".to_owned());
        b.push("G0 Z5".to_owned());
    }
    b.push("G0 X5 Y15".to_owned());
    b.push(format!("G0 Z{}", f(surface(5.0) + dz)));
    b.push(format!("G1 X30 Z{} S500 F1000", f(dz)));
    b.push("G1 X70".to_owned());
    b.push(format!("G1 X95 Z{}", f(surface(95.0) + dz)));
    b.extend(["G1 S0", "G0 Z5", "G0 X10 Y50", "G0 Z0"].map(str::to_owned));
    b.push("G1 X40 S500 F1000".to_owned());
    b.extend(["G1 S0", "M5", "G0 Z5", "M2"].map(str::to_owned));
    b
}

/// Tick `i`'s burning line (unique in the program: it names the tick's Z).
fn tick_line(i: usize, z: f64) -> String {
    format!("G1 Y8 Z{} S{} F1000", f(z), 500 + i)
}

fn files(lines: &[String]) -> [ProgramFile; 1] {
    [ProgramFile {
        name: "ruler".to_owned(),
        text: text(lines),
        tool: None,
    }]
}

fn run_with(lines: &[String], l: &LaserInput, fo: &FocusInput) -> Report {
    verify_laser_focus(&files(lines), &setup(), l, fo)
}

fn run(lines: &[String]) -> Report {
    run_with(lines, &laser(), &focus())
}

#[test]
fn a_correct_projected_program_passes() {
    let r = run(&program(0.0, None));
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::FOCUS_OFF_SURFACE), 0);
    let worst = r.metrics.laser_focus_off_mm.unwrap();
    assert!(worst < 0.002, "{worst}");
    assert!(r.metrics.laser_coverage_pct.unwrap() > 99.9);
}

#[test]
fn the_focus_2_mm_high_is_blocked_at_every_line_with_its_distance() {
    // The owner's ruler test: without the focus check this program passes with full coverage.
    let lines = program(2.0, None);
    let plain = verify_laser(&files(&lines), &setup(), &laser());
    assert!(plain.pass, "{:?}", blocks(&plain));
    assert!(plain.metrics.laser_coverage_pct.unwrap() > 99.9);
    let r = run(&lines);
    assert!(!r.pass);
    // Every tick and the long line's three moves; never the flat line.
    assert_eq!(r.count(code::FOCUS_OFF_SURFACE), TICKS.len() as u64 + 3);
    for fnd in r.with_code(code::FOCUS_OFF_SURFACE) {
        assert!((fnd.value.unwrap() - 2.0).abs() < 2e-3, "{fnd:?}");
        assert_eq!(fnd.limit, Some(0.5));
        assert!(
            fnd.message.contains("above the surface of `ruler`"),
            "{}",
            fnd.message
        );
        assert!(fnd.line < line_of(&lines, "G0 X10 Y50"), "{fnd:?}");
    }
    // One at each tick's burning line.
    for (i, &x) in TICKS.iter().enumerate() {
        let at = line_of(&lines, &tick_line(i, surface(x) + 2.0));
        assert!(
            r.with_code(code::FOCUS_OFF_SURFACE).any(|f| f.line == at),
            "tick {i}"
        );
    }
}

#[test]
fn the_focus_2_mm_low_is_blocked() {
    let r = run(&program(-2.0, None));
    assert!(!r.pass);
    assert_eq!(r.count(code::FOCUS_OFF_SURFACE), TICKS.len() as u64 + 3);
    for fnd in r.with_code(code::FOCUS_OFF_SURFACE) {
        assert!((fnd.value.unwrap() - 2.0).abs() < 2e-3, "{fnd:?}");
        assert!(fnd.message.contains("below"), "{}", fnd.message);
    }
}

#[test]
fn one_mark_off_is_reported_at_its_line_alone() {
    for (mark, off) in [(1, 2.0), (4, -2.0), (7, 0.6)] {
        let lines = program(0.0, Some((mark, off)));
        let r = run(&lines);
        assert!(!r.pass, "mark {mark}");
        assert_eq!(r.count(code::FOCUS_OFF_SURFACE), 1, "{:?}", r.findings);
        let fnd = r.with_code(code::FOCUS_OFF_SURFACE).next().unwrap();
        let z = surface(TICKS[mark]) + off;
        assert_eq!(fnd.line, line_of(&lines, &tick_line(mark, z)));
        assert!((fnd.value.unwrap() - off.abs()).abs() < 2e-3, "{fnd:?}");
        let at = fnd.at.unwrap();
        assert!((at[0] - TICKS[mark]).abs() < 1e-9, "{at:?}");
    }
    // Within the tolerance: 0.4 mm off passes.
    let r = run(&program(0.0, Some((7, 0.4))));
    assert!(r.pass, "{:?}", blocks(&r));
}

#[test]
fn a_chord_across_a_slope_break_is_judged_between_its_ends() {
    // Both ends on the surface, the break between them: at x = 30 the focus lies half the
    // rise below the top. The extreme is found at the break, not at a sample.
    let rise = -surface(20.0);
    let mut out = Vec::new();
    let mut skip = 0;
    for l in program(0.0, None) {
        if skip > 0 {
            skip -= 1;
        } else if l == "G0 X5 Y15" {
            // In place of the long line's approach, descent and three burning moves.
            out.push("G0 X20 Y15".to_owned());
            out.push(format!("G0 Z{}", f(surface(20.0))));
            out.push("G1 X40 Z0 S500 F1000".to_owned());
            out.push("G1 X95 Z0".to_owned());
            skip = 4;
        } else {
            out.push(l);
        }
    }
    let r = run_with(&out, &laser(), &focus());
    let worst = r
        .with_code(code::FOCUS_OFF_SURFACE)
        .find(|f| f.line == line_of(&out, "G1 X40 Z0 S500 F1000"))
        .expect("the chord");
    assert!(
        (worst.value.unwrap() - rise / 2.0).abs() < 2e-3,
        "{worst:?}"
    );
    let at = worst.at.unwrap();
    assert!((at[0] - 30.0).abs() < 1e-6, "{at:?}");
    assert!(worst.message.contains("below"), "{}", worst.message);
    // Along the top and down the right slope at z = 0: up to 25 · tan 16° above.
    let right = r
        .with_code(code::FOCUS_OFF_SURFACE)
        .find(|f| f.line == line_of(&out, "G1 X95 Z0"))
        .expect("the right slope");
    assert!(
        (right.value.unwrap() - 25.0 * slope()).abs() < 2e-3,
        "{right:?}"
    );
}

#[test]
fn a_burn_over_no_surface_is_reported() {
    // The tick drawn on past the ruler's edge (y = 20) and burnt there at the last height.
    let mut l = laser();
    l.lines[0].points = vec![p2(10.0, 2.0), p2(10.0, 25.0)];
    let z = surface(10.0);
    let lines: Vec<String> = program(0.0, None)
        .into_iter()
        .map(|s| {
            if s == tick_line(0, z) {
                format!("G1 Y25 Z{} S500 F1000", f(z))
            } else {
                s
            }
        })
        .collect();
    let r = run_with(&lines, &l, &focus());
    assert!(!r.pass);
    let fnd = r
        .with_code(code::FOCUS_OFF_SURFACE)
        .next()
        .expect("no surface");
    assert!(fnd.message.contains("no surface"), "{}", fnd.message);
    assert_eq!(fnd.value, None);
    assert!(fnd.at.unwrap()[1] > 20.0);
}

#[test]
fn passes_lowered_by_the_focus_step_fit_and_a_deeper_one_does_not() {
    let mut fo = focus();
    for fl in &mut fo.lines {
        fl.passes = 3;
        fl.focus_step = 0.5;
    }
    // Every line burnt 1 mm below the surface: the third pass.
    let r = run_with(&program(-1.0, None), &laser(), &fo);
    assert!(r.pass, "{:?}", blocks(&r));
    // 2 mm below: 1 mm past the deepest pass.
    let r = run_with(&program(-2.0, None), &laser(), &fo);
    assert!(!r.pass);
    let fnd = r.with_code(code::FOCUS_OFF_SURFACE).next().unwrap();
    assert!((fnd.value.unwrap() - 1.0).abs() < 2e-3, "{fnd:?}");
    // Above the surface no pass fits.
    let r = run_with(&program(1.0, None), &laser(), &fo);
    assert!(r.count(code::FOCUS_OFF_SURFACE) > 0);
}

#[test]
fn without_projected_lines_nothing_is_judged() {
    let r = run_with(&program(2.0, None), &laser(), &FocusInput::default());
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.metrics.laser_focus_off_mm, None);
}

#[test]
fn focus_data_that_do_not_fit_the_drawing_are_invalid_input() {
    let bad: [fn(&mut FocusInput); 8] = [
        |f| f.lines[0].line = 99,
        |f| f.lines[1].line = 0,
        |f| f.lines[0].surface = 1,
        |f| f.lines[0].tolerance = 0.0,
        |f| f.lines[0].tolerance = f64::NAN,
        |f| f.lines[0].passes = 0,
        |f| f.lines[0].focus_step = -1.0,
        |f| f.lines[0].focus_step = f64::INFINITY,
    ];
    for (i, b) in bad.iter().enumerate() {
        let mut fo = focus();
        b(&mut fo);
        let r = run_with(&program(0.0, None), &laser(), &fo);
        assert!(!r.pass, "case {i}");
        assert!(
            r.count(code::INVALID_INPUT) > 0,
            "case {i}: {:?}",
            blocks(&r)
        );
    }
}

/// The ruler raised `dz` (a second surface for the same drawing).
fn raised(dz: f64) -> Mesh {
    let r = ruler();
    Mesh::new(
        r.vertices().iter().map(|p| v(p.x, p.y, p.z + dz)).collect(),
        r.triangles().to_vec(),
    )
    .unwrap()
}

#[test]
fn the_metric_is_the_best_fitting_lines_distance() {
    // Tick 0 drawn twice: onto the ruler (tried first) and onto the ruler raised 1 mm, and burnt
    // on the raised one. It fits the second line, so it passes, and the metric is that line's
    // distance (about 0), not the first line's 1 mm.
    let mut l = laser();
    let tick0 = l.lines[0].clone();
    l.lines.push(tick0);
    let mut fo = focus();
    fo.surfaces.push(FocusSurface {
        name: "raised".to_owned(),
        mesh: raised(1.0),
    });
    fo.lines.push(FocusLine {
        line: l.lines.len() - 1,
        surface: 1,
        tolerance: 0.5,
        passes: 1,
        focus_step: 0.0,
    });
    let r = run_with(&program(0.0, Some((0, 1.0))), &l, &fo);
    assert!(r.pass, "{:?}", blocks(&r));
    let worst = r.metrics.laser_focus_off_mm.unwrap();
    assert!(worst < 0.002, "{worst}");
}

/// `program(0, None)` with every burn repeated `step` lower: two passes.
fn two_passes(step: f64) -> Vec<String> {
    let first = program(0.0, None);
    let second = program(-step, None);
    let body = |p: &[String]| -> Vec<String> {
        let a = p.iter().position(|l| l == "M4 S0").unwrap() + 1;
        let b = p.iter().position(|l| l == "M5").unwrap();
        p[a..b].to_vec()
    };
    let end = first.iter().position(|l| l == "M5").unwrap();
    let mut out = first[..end].to_vec();
    out.push("G0 Z5".to_owned());
    out.extend(body(&second));
    out.extend(first[end..].iter().cloned());
    out
}

#[test]
fn the_metric_is_the_nearest_passs_distance() {
    // Two passes 0.2 mm apart, 0.5 mm tolerance: the second pass lies within the first's
    // tolerance too, but it is measured from its own pass, so the metric is about 0, not 0.2.
    let mut fo = focus();
    for fl in &mut fo.lines {
        fl.passes = 2;
        fl.focus_step = 0.2;
    }
    let r = run_with(&two_passes(0.2), &laser(), &fo);
    assert!(r.pass, "{:?}", blocks(&r));
    let worst = r.metrics.laser_focus_off_mm.unwrap();
    assert!(worst < 0.002, "{worst}");
}
