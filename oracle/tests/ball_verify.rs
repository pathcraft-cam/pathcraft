//! Ball and bull-nose tools through `verify` (M3.3): the tool data as the oracle reads it, the
//! measured scallop in the report, and injected faults caught at their line.

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::profile::CutterShape;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;

fn tool(c: Cutter) -> pathcraft_tool::Tool {
    let mut t = flat_tool(1, 6.0);
    t.cutter = c;
    t
}

#[test]
fn ball_and_bull_nose_tool_data_as_the_oracle_reads_it() {
    let m = ToolModel::from_tool(&tool(Cutter::Ball { d: 6.0 })).unwrap();
    assert!(matches!(m.shape, CutterShape::Ball { radius, .. } if radius == 3.0));
    // The measured diameter scales a ball.
    let mut t = tool(Cutter::Ball { d: 6.0 });
    t.measured_d = Some(5.98);
    let m = ToolModel::from_tool(&t).unwrap();
    assert!(matches!(m.shape, CutterShape::Ball { radius, .. } if radius == 2.99));
    // A bull-nose keeps its corner; the measured diameter replaces the side's.
    let mut t = tool(Cutter::Bull { d: 6.0, r: 1.0 });
    t.measured_d = Some(5.98);
    let m = ToolModel::from_tool(&t).unwrap();
    assert!(matches!(
        m.shape,
        CutterShape::Bull { radius, corner, .. } if radius == 2.99 && corner == 1.0
    ));
    // The oracle checks the corner itself.
    for r in [0.0, -1.0, 3.0, 4.0, f64::NAN] {
        assert!(
            ToolModel::from_tool(&tool(Cutter::Bull { d: 6.0, r })).is_err(),
            "{r}"
        );
    }
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.tools.insert(1, tool(Cutter::Bull { d: 6.0, r: 3.0 }));
    let r = verify(
        &text(&program(&facing(-4.0, 24.0, 0.0, 20.0, -1.0, 4.0))),
        &inp,
    );
    assert!(!r.pass);
    assert_eq!(r.count(code::INVALID_INPUT), 1);
}

#[test]
fn a_ball_raster_reports_its_scallop_and_full_coverage() {
    // A floor at z = −1 under the whole stock; a ball R3 raster along X at stepover 1.0 with
    // the passes on cell centres: the cusps are measured exactly (oracle.md §4).
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 10.0, -1.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 10.0, 0.0),
    );
    inp.tools.insert(1, tool(Cutter::Ball { d: 6.0 }));
    // Declared for the operation: above the cusp height, so the cusps count as covered.
    inp.expect.scallop_max = 0.05;
    let mut body = vec![
        "G0 X-4 Y0.025".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-1 F300".to_owned(),
    ];
    let mut right = true;
    for k in 0..=10 {
        let y = 0.025 + k as f64;
        if k > 0 {
            body.push(format!("G1 Y{} F1000", f(y)));
        }
        body.push(format!("G1 X{} F1000", f(if right { 24.0 } else { -4.0 })));
        right = !right;
    }
    body.push("G0 Z5".to_owned());
    let r = verify(&text(&program(&body)), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let h_true = 3.0 - (9.0f64 - 0.25).sqrt();
    let s = r.metrics.scallop_mm.expect("scallop for a ball");
    assert!((s - h_true).abs() < 1e-4, "measured {s}, true {h_true}");
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.metrics.coverage_pct, 100.0);
    // A flat-cutter program reports none (its goldens stay as they are).
    inp.tools.insert(1, flat_tool(1, 6.0));
    let r = verify(&text(&program(&body)), &inp);
    assert_eq!(r.metrics.scallop_mm, None);
}

#[test]
fn ball_and_bull_nose_faults_are_caught_at_their_line() {
    // The block of faults.rs: a 10 × 10 block in 20 × 20 stock, the cutter along its y = 5 wall.
    for c in [Cutter::Ball { d: 6.0 }, Cutter::Bull { d: 6.0, r: 1.0 }] {
        let mut inp = input(
            box_mesh(v(5.0, 5.0, -10.0), v(15.0, 15.0, 0.0)),
            v(0.0, 0.0, -10.0),
            v(20.0, 20.0, 0.0),
        );
        inp.tools.insert(1, tool(c));
        for (depth, what) in [(0.5, "0.5 mm"), (0.02, "0.02 mm sideways")] {
            let body = vec![
                "G0 X-4 Y2".to_owned(),
                "G0 Z1".to_owned(),
                "G1 Z-5 F300".to_owned(),
                "G1 X24 F1000".to_owned(),
                format!("G1 Y{}", f(2.0 + depth)),
                "G1 X-4 F1000".to_owned(),
                "G0 Z5".to_owned(),
            ];
            let lines = program(&body);
            let bad = line_of(&lines, "G1 X-4 F1000");
            let r = verify(&text(&lines), &inp);
            assert!(!r.pass, "{c:?} {what}");
            let g: Vec<_> = r.with_code(code::GOUGE).collect();
            assert!(g.iter().any(|f| f.line == bad), "{c:?} {what}: {g:?}");
            // The exact finder measures how deep the cutter reaches into the wall; the heightmap
            // finder measures the stock left below the block's top, which the cutter's side
            // above the corner also cut away (a vertical depth, larger).
            let d = g
                .iter()
                .filter(|f| f.detail.as_deref() == Some("exact"))
                .filter_map(|f| f.value)
                .fold(0.0, f64::max);
            assert!((d - depth).abs() < 1e-3, "{c:?} {what}: exact depth {d}");
        }
        // Tangent to the wall: no gouge.
        let body = vec![
            "G0 X-4 Y2".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-5 F300".to_owned(),
            "G1 X24 F1000".to_owned(),
            "G0 Z5".to_owned(),
        ];
        let r = verify(&text(&program(&body)), &inp);
        assert!(r.pass, "{c:?}: {:?}", blocks(&r));
    }
}
