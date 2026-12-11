//! Target faces (M2h.13, oracle.md §2 step 4): when the job finishes only some faces of the part
//! (`expect.target_triangles`), leftover nearer another face is `unselected_leftover`, a metric
//! outside the coverage share, and everything else is judged as before: leftover just past
//! `tol.leftover` on a target face is still `unexpected_leftover`, and a gouge into any face is
//! still a block.
//!
//! The part is a 20 × 20 plate with its top at z = -5 in a stock up to z = 0, faced flat with
//! the 6 mm flat cutter. Its triangles (`box_mesh`): 0–1 bottom, 2–3 top, 4–5 y = 0, 6–7 y = 20,
//! 8–9 x = 0, 10–11 x = 20.

mod common;
use common::*;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

const CELL: f64 = 0.25;

/// The plate, judged with no scallop allowance, so leftover counts from `tol.leftover`.
fn plate(target: Option<Vec<bool>>) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.resolution.cell = CELL;
    inp.expect.scallop_max = 0.0;
    inp.expect.target_triangles = target;
    inp
}

/// A mask with the triangles `on` as targets.
fn mask(on: &[usize]) -> Vec<bool> {
    (0..12).map(|t| on.contains(&t)).collect()
}

/// The plate faced flat at `z`, the tool reaching past every edge.
fn faced(z: f64, target: Option<Vec<bool>>) -> Report {
    let l = program(&facing(-3.5, 23.5, -3.5, 23.5, z, 4.0));
    verify(&text(&l), &plate(target))
}

/// The total area of the `unexpected_leftover` regions (mm²).
fn unexpected_area(r: &Report) -> f64 {
    r.with_code(code::UNEXPECTED_LEFTOVER)
        .map(|f| {
            f.detail
                .as_deref()
                .and_then(|d| d.strip_prefix("area_mm2="))
                .and_then(|a| a.parse::<f64>().ok())
                .expect("an area")
        })
        .sum()
}

/// Leftover 0.021 mm above a target face, just past `tol.leftover` (0.02 mm), is reported as
/// before; above a face that is not a target it is excused, with its area and height in the
/// metric, and leaves the coverage share.
#[test]
fn leftover_just_past_the_tolerance_on_a_target_face_is_reported() {
    let tol = tolerances();
    assert_eq!(
        tol.leftover_mm, 0.02,
        "the test is set just past the owner's value"
    );
    let z = -5.0 + 0.021;
    let top = faced(z, Some(mask(&[2, 3])));
    assert!(top.pass, "{:?}", blocks(&top));
    assert!(top.count(code::UNEXPECTED_LEFTOVER) >= 1);
    assert!(
        (unexpected_area(&top) - 400.0).abs() < 1e-6,
        "{}",
        unexpected_area(&top)
    );
    assert_eq!(top.metrics.unselected_leftover_area_mm2, 0.0);
    // The same stock judged with only the walls and the bottom as targets: all excused.
    let walls = faced(z, Some(mask(&[0, 1, 4, 5, 6, 7, 8, 9, 10, 11])));
    assert!(walls.pass, "{:?}", blocks(&walls));
    assert_eq!(walls.count(code::UNEXPECTED_LEFTOVER), 0);
    assert!((walls.metrics.unselected_leftover_area_mm2 - 400.0).abs() < 1e-6);
    let h = walls.metrics.unselected_leftover_max_mm;
    assert!((h - 0.021).abs() < 1e-5, "{h}");
    assert_eq!(walls.metrics.coverage_pct, 100.0);
}

/// The boundary in both directions, beside the target face x = 0 (the only target): stock 1 mm
/// above the top, in the column of cells next to the wall (x = 0.125), is 1.0078 mm from the
/// wall and 1 mm from the top, nearer the top by less than `tol.gouge` (0.01 mm), so it is the
/// target's and reported; at 0.5 mm above the top that column is nearer the top by 0.015 mm,
/// more than `tol.gouge`, and is excused. Every other column is excused in both.
#[test]
fn the_tie_margin_decides_next_to_the_target_face() {
    let tol = tolerances();
    assert_eq!(
        tol.gouge_mm, 0.01,
        "the test is set around the owner's value"
    );
    let wall = Some(mask(&[8, 9]));
    let column = 80.0 * CELL * CELL;
    let thick = faced(-4.0, wall.clone());
    assert!(
        (unexpected_area(&thick) - column).abs() < 1e-6,
        "{}",
        unexpected_area(&thick)
    );
    assert!((thick.metrics.unselected_leftover_area_mm2 - (400.0 - column)).abs() < 1e-6);
    let thin = faced(-4.5, wall);
    assert_eq!(
        thin.count(code::UNEXPECTED_LEFTOVER),
        0,
        "{:?}",
        thin.findings
    );
    assert!((thin.metrics.unselected_leftover_area_mm2 - 400.0).abs() < 1e-6);
}

/// A gouge into a face that is not a target is still a gouge, a block: the target faces only
/// say which leftover counts.
#[test]
fn a_gouge_into_a_face_that_is_not_a_target_is_still_blocked() {
    let r = faced(-5.5, Some(mask(&[4, 5, 6, 7, 8, 9, 10, 11])));
    assert!(!r.pass);
    assert!(r.count(code::GOUGE) >= 1, "{:?}", blocks(&r));
    assert!(r.metrics.max_gouge_mm > 0.4);
}

/// Every triangle a target is the whole part: the report is the one without a mask.
#[test]
fn every_triangle_a_target_is_the_whole_part() {
    for z in [-5.0 + 0.021, -4.0, -5.5] {
        let none = faced(z, None);
        let all = faced(z, Some(vec![true; 12]));
        assert_eq!(none, all, "z = {z}");
    }
}

/// A mask that does not fit the part, or names no triangle, is `invalid_input`.
#[test]
fn a_malformed_mask_is_invalid_input() {
    for bad in [vec![true; 11], vec![false; 12], vec![]] {
        let r = faced(-4.0, Some(bad.clone()));
        assert!(!r.pass, "{bad:?}");
        assert_eq!(r.count(code::INVALID_INPUT), 1, "{bad:?}: {:?}", blocks(&r));
    }
}
