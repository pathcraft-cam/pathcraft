//! Analytic tests with known answers (oracle.md §4): facing flatness and faced volume.

mod common;
use common::*;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::verify_sequence_with_stock;

/// Faces `w × h` stock 1 mm down to the part top and returns (report, flatness, V_sim, V_true,
/// bound).
fn face(w: f64, h: f64) -> (pathcraft_oracle::Report, f64, f64, f64, f64) {
    let d = 1.0;
    let part = box_mesh(v(0.0, 0.0, -10.0), v(w, h, -d));
    let inp = input(part, v(0.0, 0.0, -10.0), v(w, h, 0.0));
    let lines = program(&facing(-4.0, w + 4.0, 0.0, h, -d, 4.0));
    let file = ProgramFile {
        name: "facing".into(),
        text: text(&lines),
        tool: None,
    };
    let (r, hm) = verify_sequence_with_stock(&[file], &inp);
    let hm = hm.unwrap();
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for j in 0..hm.grid.ny {
        for i in 0..hm.grid.nx {
            if hm.initial(&inp.stock, i, j) > -10.0 {
                let z = hm.cell(i, j).unwrap().0 as f64;
                lo = lo.min(z);
                hi = hi.max(z);
            }
        }
    }
    let v_true = w * h * d;
    let bound = (2.0f64.sqrt() * 2.0 * (w + h) * hm.grid.cell * d).min(0.01 * v_true);
    let v_sim = r.metrics.removed_volume_mm3;
    (r, hi - lo, v_sim, v_true, bound)
}

#[test]
fn facing_is_flat_and_its_volume_is_within_the_bound_on_three_stock_sizes() {
    for (w, h) in [(20.0, 20.0), (13.37, 7.91), (31.02, 18.53)] {
        let (r, flat, v_sim, v_true, bound) = face(w, h);
        assert!(r.pass, "{w}x{h}: {:?}", blocks(&r));
        assert_eq!(flat, 0.0, "{w}x{h}: flatness");
        assert_eq!(r.metrics.coverage_pct, 100.0, "{w}x{h}");
        assert_eq!(r.count(pathcraft_oracle::code::UNEXPECTED_LEFTOVER), 0);
        let err = (v_sim - v_true).abs();
        println!(
            "facing {w} x {h}: V_sim {v_sim:.4} mm³, V_true {v_true:.4} mm³, error {err:.4} mm³ ({:.4} %), bound {bound:.4} mm³",
            100.0 * err / v_true
        );
        assert!(err <= bound, "{w}x{h}: |{v_sim} - {v_true}| > {bound}");
    }
}

#[test]
fn leftover_is_a_warning_with_its_region() {
    // Faces only half of the stock: the other half is unexpected leftover (warn, not block).
    let part = box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -1.0));
    let inp = input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    let lines = program(&facing(-4.0, 24.0, 0.0, 8.0, -1.0, 4.0));
    let r = pathcraft_oracle::verify(&text(&lines), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let l: Vec<_> = r
        .with_code(pathcraft_oracle::code::UNEXPECTED_LEFTOVER)
        .collect();
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].severity, pathcraft_oracle::Severity::Warn);
    assert!((l[0].value.unwrap() - 1.0).abs() < 1e-6);
    assert!(r.metrics.coverage_pct < 100.0);
    assert!((r.metrics.max_leftover_mm - 1.0).abs() < 1e-6);

    // Declared as ignored: reported as a metric with its area, still not hidden.
    let mut inp = inp;
    inp.expect.ignore_regions = vec![pathcraft_oracle::IgnoreRegion {
        min_x: -10.0,
        min_y: 11.0,
        max_x: 30.0,
        max_y: 30.0,
    }];
    let r = pathcraft_oracle::verify(&text(&lines), &inp);
    assert_eq!(r.count(pathcraft_oracle::code::UNEXPECTED_LEFTOVER), 0);
    assert_eq!(r.count(pathcraft_oracle::code::IGNORED_LEFTOVER), 1);
    assert!(r.metrics.ignored_leftover_area_mm2 > 100.0);
}
