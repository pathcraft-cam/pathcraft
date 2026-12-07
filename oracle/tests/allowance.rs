//! The allowance dilation includes the cells exactly at its radius (D84, issue #190): with a
//! radius that is a whole number of cells, membership is decided in whole cells, so a 0.3 mm
//! allowance on 0.05 mm cells reaches the cell 6 cells away, which floating point (6 × 0.05 >
//! 0.3) left out. Stock left at the allowance beside a wall then reads as covered, and stock
//! left one cell past it is still unexpected leftover.

mod common;
use common::*;
use pathcraft_oracle::Report;
use pathcraft_oracle::achievable::allowance_disc;
use pathcraft_oracle::achievable::disc;
use pathcraft_oracle::code;

/// Whether the disc (spans per row offset) holds the offset `(di, dj)`.
fn holds(d: &[(i64, i64)], di: i64, dj: i64) -> bool {
    d.iter().any(|&(r, w)| r == dj && di.abs() <= w)
}

#[test]
fn a_whole_number_of_cells_holds_the_cells_at_the_radius() {
    let (r, cell) = (0.3, 0.05);
    // The floating-point test misses the cells 6 cells out along the axes.
    let plain = disc(r, cell);
    assert!(!holds(&plain, 6, 0) && !holds(&plain, 0, 6));
    let d = allowance_disc(r, cell);
    for (di, dj) in [(6, 0), (-6, 0), (0, 6), (0, -6)] {
        assert!(holds(&d, di, dj), "({di}, {dj})");
    }
    // Exactly the offsets with di² + dj² ≤ 36, nothing past them.
    for dj in -8i64..=8 {
        for di in -8i64..=8 {
            assert_eq!(holds(&d, di, dj), di * di + dj * dj <= 36, "({di}, {dj})");
        }
    }
    // A radius off a whole number of cells by more than the epsilon keeps the plain test.
    for r in [0.32, 0.31, 0.3 + 1e-6, 0.0251] {
        assert_eq!(allowance_disc(r, cell), disc(r, cell), "{r}");
    }
    // Within it, the whole-cell test (the epsilon is relative).
    assert_eq!(allowance_disc(0.3 * (1.0 + 5e-10), cell), d);
    assert_eq!(allowance_disc(0.3 * (1.0 - 5e-10), cell), d);
    // Degenerate input gives no disc, never a panic.
    for (r, c) in [
        (f64::NAN, cell),
        (-1.0, cell),
        (r, 0.0),
        (f64::INFINITY, cell),
    ] {
        assert!(allowance_disc(r, c).is_empty(), "{r} {c}");
    }
    assert_eq!(allowance_disc(0.0, cell), vec![(0, 0)]);
}

/// A block standing 10 mm high with its wall at x = 10 on a cell boundary (the stock starts at
/// x = 4.0, a whole number of cells away), allowance_xy 0.3 mm, and a 6 mm end mill run down the
/// wall at full depth with its edge `left` mm off the wall. Returns the report.
fn beside_the_wall(left: f64) -> Report {
    let mut inp = input(
        box_mesh(v(10.0, 0.0, -10.0), v(30.0, 40.0, 0.0)),
        v(4.0, 0.0, -10.0),
        v(30.0, 40.0, 0.0),
    );
    inp.expect.allowance_xy = 0.3;
    let x = 10.0 - left - 3.0;
    let body = vec![
        format!("G0 X{x:.4} Y-5"),
        "G0 Z1".to_owned(),
        "G1 Z-10 F300".to_owned(),
        "G1 Y45 F800".to_owned(),
        "G0 Z5".to_owned(),
    ];
    pathcraft_oracle::verify(&text(&program(&body)), &inp)
}

#[test]
fn stock_left_at_the_allowance_beside_a_wall_is_covered() {
    // 0.301 mm: the allowance and the strategies' 0.001 mm wall margin. Before D84 the cells
    // 0.275 mm off the wall (6 cells from the wall's first part cell) read as 10 mm of leftover.
    let r = beside_the_wall(0.301);
    assert_eq!(
        r.with_code(code::UNEXPECTED_LEFTOVER).count(),
        0,
        "{:?}",
        r.findings
    );
    assert_eq!(r.metrics.max_leftover_mm, 0.0);
}

#[test]
fn stock_one_cell_past_the_allowance_is_still_reported() {
    // 0.351 mm: the cells 0.325 mm off the wall stand, 7 cells from the part, past the
    // dilation; the tool could have taken them.
    let r = beside_the_wall(0.351);
    let found: Vec<_> = r.with_code(code::UNEXPECTED_LEFTOVER).collect();
    assert!(!found.is_empty(), "{:?}", r.findings);
    let at = found[0].at.unwrap();
    assert!((at[0] - 9.675).abs() < 1e-9, "{at:?}");
    assert!(
        r.metrics.max_leftover_mm > 9.9,
        "{}",
        r.metrics.max_leftover_mm
    );
}
