//! Metamorphic tests of the whole report (oracle.md §4): translating part, stock and program by
//! whole cells gives the same report, translated; a quarter turn about Z that maps the grid onto
//! itself gives the same counts and extremes.

mod common;
use common::*;
use pathcraft_oracle::Report;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::verify;

/// A block in larger stock, a facing pass over part of it, and a wall pass pushed 0.5 mm into
/// the block: gouges, leftover and coverage all non-trivial.
fn case() -> (VerifyInput, Vec<String>) {
    let inp = input(
        box_mesh(v(5.0, 5.0, -10.0), v(15.0, 15.0, -1.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    let mut body = facing(-4.0, 24.0, 0.0, 12.0, -1.0, 4.0);
    body.extend([
        "G0 X-4 Y2".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-5 F300".to_owned(),
        "G1 X24 F1000".to_owned(),
        "G1 Y2.5".to_owned(),
        "G1 X-4".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    (inp, program(&body))
}

fn transformed(map: impl Fn(f64, f64) -> (f64, f64) + Copy) -> (VerifyInput, Vec<String>) {
    let (mut inp, lines) = case();
    let lines = map_program(&lines, (inp.start.x, inp.start.y), map);
    inp.part = map_mesh(&inp.part, map);
    if let StockShape::Box { min, max } = inp.stock {
        let (ax, ay) = map(min.x, min.y);
        let (bx, by) = map(max.x, max.y);
        inp.stock = StockShape::Box {
            min: v(ax.min(bx), ay.min(by), min.z),
            max: v(ax.max(bx), ay.max(by), max.z),
        };
    }
    let (sx, sy) = map(inp.start.x, inp.start.y);
    inp.start = v(sx, sy, inp.start.z);
    (inp, lines)
}

fn same_counts_and_extremes(a: &Report, b: &Report) {
    assert_eq!(a.pass, b.pass);
    assert_eq!(a.counts, b.counts);
    let (ma, mb) = (&a.metrics, &b.metrics);
    assert_eq!(ma.coverage_pct, mb.coverage_pct);
    assert_eq!(ma.grid_cells, mb.grid_cells);
    assert!((ma.removed_volume_mm3 - mb.removed_volume_mm3).abs() <= 1e-9 * ma.removed_volume_mm3);
    assert!((ma.max_gouge_mm - mb.max_gouge_mm).abs() <= 1e-9);
    assert!((ma.max_leftover_mm - mb.max_leftover_mm).abs() <= 1e-9);
    let values = |r: &Report| -> Vec<(&str, usize, Option<f64>)> {
        let mut v: Vec<_> = r
            .findings
            .iter()
            .map(|f| (f.code, f.line, f.value))
            .collect();
        v.sort_by(|x, y| x.0.cmp(y.0).then(x.1.cmp(&y.1)));
        v
    };
    for (x, y) in values(a).iter().zip(values(b).iter()) {
        assert_eq!((x.0, x.1), (y.0, y.1));
        match (x.2, y.2) {
            (Some(p), Some(q)) => assert!((p - q).abs() <= 1e-6, "{x:?} vs {y:?}"),
            (p, q) => assert_eq!(p, q),
        }
    }
}

#[test]
fn the_base_case_has_findings_of_every_kind() {
    let (inp, lines) = case();
    let r = verify(&text(&lines), &inp);
    assert!(r.count(pathcraft_oracle::code::GOUGE) >= 2);
    assert!(r.count(pathcraft_oracle::code::UNEXPECTED_LEFTOVER) >= 1);
    assert!(r.metrics.coverage_pct > 10.0 && r.metrics.coverage_pct < 100.0);
}

#[test]
fn translation_by_whole_cells_translates_the_report() {
    let (inp, lines) = case();
    let base = verify(&text(&lines), &inp);
    // 20 cells = 1 mm in X, 40 cells = 2 mm in Y.
    let (inp2, lines2) = transformed(|x, y| (x + 1.0, y + 2.0));
    let moved = verify(&text(&lines2), &inp2);
    same_counts_and_extremes(&base, &moved);
    for (a, b) in base.findings.iter().zip(&moved.findings) {
        assert_eq!((a.code, a.line), (b.code, b.line));
        match (a.at, b.at) {
            (Some(p), Some(q)) => {
                assert!(
                    (p[0] + 1.0 - q[0]).abs() < 1e-6 && (p[1] + 2.0 - q[1]).abs() < 1e-6,
                    "{a:?} vs {b:?}"
                );
                assert!((p[2] - q[2]).abs() < 1e-6);
            }
            (p, q) => assert_eq!(p, q),
        }
    }
}

#[test]
fn a_quarter_turn_about_z_keeps_counts_and_extremes() {
    let (inp, lines) = case();
    let base = verify(&text(&lines), &inp);
    let (inp2, lines2) = transformed(|x, y| (-y, x));
    let turned = verify(&text(&lines2), &inp2);
    same_counts_and_extremes(&base, &turned);
}
