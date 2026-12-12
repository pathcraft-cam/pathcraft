//! Rotary setups judged on the tri-dexel stock (M6.8, D68; oracle.md §2 step 3): the cut at
//! every index, the exact part check and the workpiece-frame fixtures in the frame where the tool
//! axis is +Z, machine-frame fixtures in machine coordinates, and rapids at a turned axis
//! against the stock. Hand-written programs with injected faults, each found at its line.
//!
//! The machine is a fourth axis (A about X through the WCS origin, D63), the clearance
//! cylinder `safe_r` = 20 mm, T1 the 6 mm flat cutter. The stock is a 40 × 20 × 20 mm bar about
//! the axis and the part a 40 × 16 × 16 mm bar inside it: each face is 2 mm under the stock's.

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
use pathcraft_oracle::Severity;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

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

fn bar() -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, 8.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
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
    };
    inp.resolution.cell = 0.25;
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

/// No block but the refusal of the leftover and coverage judging on the rays, which lands with
/// the rest of M6.8.
fn passes(r: &Report) -> bool {
    r.findings.iter().all(|f| {
        f.severity != Severity::Block
            || (f.code == code::UNSUPPORTED
                && f.message
                    .contains("leftover and coverage of a rotary setup"))
    })
}

/// One face at the current index: a zigzag at the machine's `z` across the bar, from beside
/// it, back up to Z30.
fn face(z: f64) -> Vec<String> {
    let mut b = vec!["G0 X-5 Y-13".to_owned(), format!("G1 Z{} F300", f(z))];
    let mut y = -13.0;
    let mut right = true;
    while y <= 13.0 + 1e-9 {
        b.push(format!(
            "G1 X{} Y{} F1000",
            if right { 45 } else { -5 },
            f(y)
        ));
        right = !right;
        y += 4.0;
        if y <= 13.0 + 1e-9 {
            b.push(format!("G1 Y{}", f(y)));
        }
    }
    b.push("G0 Z30".to_owned());
    b
}

fn program(body: &[String]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary judging test)",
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

/// The faces at `indices` (degrees), each cut at the machine's `z`.
fn faces(indices: &[(f64, f64)]) -> Vec<String> {
    let mut b = Vec::new();
    for &(a, z) in indices {
        b.push(format!("G0 A{}", f(a)));
        b.extend(face(z));
    }
    b
}

/// A square bar faced at 0, 90, 180 and 270 degrees down to the part on each face: no gouge,
/// no contact, and the removed volume is the stock less the part, 16 000 − 10 240 mm³, within
/// the rays' sampling of the four faces.
#[test]
fn a_square_bar_faced_at_four_indices() {
    let l = program(&faces(&[
        (0.0, 8.0),
        (90.0, 8.0),
        (180.0, 8.0),
        (270.0, 8.0),
    ]));
    let r = verify(&text(&l), &bar());
    assert!(passes(&r), "{:?}", blocks(&r));
    let removed = r.metrics.removed_volume_mm3;
    let want = 16000.0 - 10240.0;
    assert!(
        (removed - want).abs() < 4.0 * 40.0 * 20.0 * 0.25,
        "{removed} vs {want}"
    );
    assert!(r.metrics.grid_cells > 0 && r.metrics.cell_mm == 0.25);
}

/// An injected gouge at A = 90: the face cut 0.5 mm into the part is `gouge` (the exact check,
/// turned), first at the pass that reaches the part (the one at y = −13 stays beside it).
#[test]
fn a_gouge_at_a_turned_index_is_found_at_its_line() {
    let l = program(&faces(&[(90.0, 7.5)]));
    let r = verify(&text(&l), &bar());
    assert!(!r.pass);
    let g: Vec<_> = r.with_code(code::GOUGE).collect();
    assert!(!g.is_empty(), "{:?}", blocks(&r));
    let first = g.iter().map(|f| f.line).min().expect("a line");
    assert_eq!(
        first,
        line_of(&l, "G1 X-5 Y-9.000 F1000"),
        "{:?}",
        blocks(&r)
    );
    let depth = g.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((depth - 0.5).abs() < 1e-3, "{depth}");
    assert!(
        g.iter()
            .all(|f| f.detail.as_deref() == Some("exact, turned"))
    );
}

/// A workpiece-frame clamp at the bar's end turns with the part: facing at A = 90 runs into
/// it, `fixture_contact`; at a depth that stays above it, nothing.
#[test]
fn a_workpiece_frame_clamp_turns_with_the_part() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "end clamp".into(),
        min: v(41.0, -12.0, -12.0),
        max: v(44.0, 12.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let l = program(&faces(&[(90.0, 8.0)]));
    let r = verify(&text(&l), &inp);
    assert!(r.count(code::FIXTURE_CONTACT) >= 1, "{:?}", blocks(&r));
    let mut clear = bar();
    clear.fixtures.push(KeepOut {
        name: "far clamp".into(),
        min: v(50.0, -12.0, -12.0),
        max: v(53.0, 12.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let r = verify(&text(&l), &clear);
    assert!(passes(&r), "{:?}", blocks(&r));
}

/// A machine-frame keep-out (a rotary unit's body, say) does not turn: an index rotation with
/// the tool standing in it is `fixture_contact` at that line, judged in machine coordinates (the
/// move that brought the tool there is found too).
#[test]
fn a_machine_frame_keep_out_is_judged_during_a_rotation() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "unit body".into(),
        min: v(18.0, -2.0, 24.0),
        max: v(22.0, 2.0, 32.0),
        frame: FixtureFrame::Machine,
    });
    let l = program(&["G0 X20 Y0".to_owned(), "G0 A90".to_owned()]);
    let r = verify(&text(&l), &inp);
    let f: Vec<_> = r.with_code(code::FIXTURE_CONTACT).collect();
    assert!(
        f.iter().any(|x| x.line == line_of(&l, "G0 A90")),
        "{:?}",
        blocks(&r)
    );
    // Beside the body, the same rotation is clear.
    let l = program(&["G0 X30 Y0".to_owned(), "G0 A90".to_owned()]);
    let r = verify(&text(&l), &inp);
    assert!(
        r.with_code(code::FIXTURE_CONTACT)
            .all(|x| x.line != line_of(&l, "G0 A90")),
        "{:?}",
        blocks(&r)
    );
}

/// A descent along the tool axis at A = 90 stops the standoff (1 mm) short of the stock: 0.5 mm
/// above it is `rapid_clearance`, 2 mm is fine.
#[test]
fn a_descent_at_a_turned_axis_keeps_the_standoff() {
    let short = program(&[
        "G0 A90".to_owned(),
        "G0 X20 Y0".to_owned(),
        "G0 Z10.5".to_owned(),
    ]);
    let r = verify(&text(&short), &bar());
    let f: Vec<_> = r.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&short, "G0 Z10.5"));
    assert!(
        (f[0].value.expect("a value") - 0.5).abs() < 0.01,
        "{:?}",
        f[0]
    );
    let ok = program(&[
        "G0 A90".to_owned(),
        "G0 X20 Y0".to_owned(),
        "G0 Z12".to_owned(),
    ]);
    assert!(passes(&verify(&text(&ok), &bar())));
}

/// Round stock: a face cut at A = 90 on a cylinder of radius 10 about the axis removes the
/// circular segment above the cut along the bar, without a block.
#[test]
fn cylinder_stock_is_cut_at_a_turned_index() {
    let mut inp = bar();
    inp.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    let l = program(&faces(&[(90.0, 8.0)]));
    let r = verify(&text(&l), &inp);
    assert!(passes(&r), "{:?}", blocks(&r));
    // The segment of a circle of radius 10 above a chord 8 from its centre, times 40 mm.
    let (rad, d) = (10.0f64, 8.0f64);
    let seg = rad * rad * pathcraft_geom::m::acos(d / rad) - d * (rad * rad - d * d).sqrt();
    let want = seg * 40.0;
    let removed = r.metrics.removed_volume_mm3;
    assert!((removed - want).abs() < 0.15 * want, "{removed} vs {want}");
}
