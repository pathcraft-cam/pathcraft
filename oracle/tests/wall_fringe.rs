//! A wall's fringe (D173, issue #282; oracle.md §2 step 4, "Unexpected leftover"): a cell whose
//! centre lies within the achievable surface's holdback (half a cell's diagonal) of a part wall
//! is measured against the part, normal to it, whatever tools are loaded; a cell just past the
//! holdback keeps the vertical measure, its full height.
//!
//! The part is a block whose wall at `x = wall` stands the whole stock height (z −10 to 0), the
//! stock reaching 8 mm past it. T1, an 8 mm flat end mill, runs along the wall at the floor
//! with its edge at x 20.0255, just past the centre of the cell at x 20.025, which it leaves
//! standing: a sliver between the wall and its edge, narrower than the cell, that the column
//! reads as 10 mm high. T2, a 90° V-bit, moves in the air: it is loaded, and the achievable
//! surface of a cone is computed per cell under a work budget. With the budget at 0 every cell
//! where the cone's surface is needed gets none and is judged against the target alone (D72),
//! which is how part 44 met it (#282): T1's surface alone excuses the fringe.

mod common;
use common::*;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_sequence;
use pathcraft_oracle::verify_sequence_with_profile_work;
use pathcraft_tool::Cutter;

/// Half the diagonal of a 0.05 mm cell: the holdback.
const HOLD: f64 = 0.035_355_339_059_327_38;

/// The block up to `x = wall`, the stock to x 28, both 20 mm across in Y and 10 mm high.
fn job(wall: f64, two_tools: bool) -> (Vec<ProgramFile>, VerifyInput) {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(wall, 20.0, 0.0)),
        v(0.0, 0.0, -10.0),
        v(28.0, 20.0, 0.0),
    );
    inp.tools.insert(1, flat_tool(1, 8.0));
    let mut t2 = flat_tool(2, 6.0);
    t2.cutter = Cutter::Vbit {
        d: 6.0,
        angle: 90.0,
        tip_d: 0.0,
    };
    inp.tools.insert(2, t2);
    let t1 = program(&[
        "G0 X24.0255 Y-5".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-10 F300".to_owned(),
        "G1 Y25 F1000".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let mut files = vec![ProgramFile {
        name: "T1".to_owned(),
        text: text(&t1),
        tool: Some(1),
    }];
    if two_tools {
        let t2 = program(&[
            "G0 X5 Y5".to_owned(),
            "G0 Z2".to_owned(),
            "G1 X10 F1000".to_owned(),
            "G0 Z5".to_owned(),
        ]);
        files.push(ProgramFile {
            name: "T2".to_owned(),
            text: text(&t2),
            tool: Some(2),
        });
    }
    (files, inp)
}

fn leftover(r: &Report) -> Vec<(f64, f64)> {
    r.with_code(code::UNEXPECTED_LEFTOVER)
        .map(|f| (f.at.map_or(f64::NAN, |p| p[0]), f.value.unwrap_or(0.0)))
        .collect()
}

/// The fringe cell's centre 0.025 mm from the wall, inside the holdback: the sliver is
/// 0.025 mm thick normal to the wall, under `scallop_max + leftover_mm` (0.03 mm), so it is no
/// leftover, with T1 alone and with the cone loaded and its surface unknown. Before D173 the
/// two-tool run reported it 10 mm high, as part 44 reported 14.2 mm.
#[test]
fn a_fringe_cell_inside_the_holdback_is_measured_against_the_wall() {
    let wall = 20.0;
    assert!(20.025 - wall < HOLD);
    let (files, inp) = job(wall, false);
    let r = verify_sequence(&files, &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(leftover(&r).is_empty(), "{:?}", leftover(&r));
    let (files, inp) = job(wall, true);
    let r = verify_sequence_with_profile_work(&files, &inp, 0);
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(leftover(&r).is_empty(), "{:?}", leftover(&r));
    assert!(
        r.metrics.max_leftover_mm < 0.03,
        "{}",
        r.metrics.max_leftover_mm
    );
}

/// Inside the holdback but thicker than the leftover limit: the wall at x 19.991, the fringe
/// cell's centre 0.034 mm from it, is still reported, at its thickness against the wall
/// (0.034 mm), not at its 10 mm of column.
#[test]
fn a_fringe_sliver_past_the_limit_is_reported_at_its_thickness() {
    let wall = 19.991;
    assert!(20.025 - wall < HOLD);
    let (files, inp) = job(wall, true);
    let r = verify_sequence_with_profile_work(&files, &inp, 0);
    let found = leftover(&r);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0].0 - 20.025).abs() < 1e-9, "{found:?}");
    assert!((found[0].1 - 0.034).abs() < 1e-6, "{found:?}");
    assert!((r.metrics.max_leftover_mm - 0.034).abs() < 1e-6);
}

/// Just past the holdback: the wall at x 19.989, the cell's centre 0.036 mm from it, more than
/// half the cell's diagonal (0.0354 mm). The cell is no fringe and keeps the vertical measure:
/// leftover at its full height, 10 mm above the floor, as the fix must not hide.
#[test]
fn a_leftover_just_past_the_holdback_is_reported_at_its_full_height() {
    let wall = 19.989;
    assert!(20.025 - wall > HOLD);
    let (files, inp) = job(wall, true);
    let r = verify_sequence_with_profile_work(&files, &inp, 0);
    let found = leftover(&r);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0].0 - 20.025).abs() < 1e-9, "{found:?}");
    assert!((found[0].1 - 10.0).abs() < 1e-6, "{found:?}");
    assert!((r.metrics.max_leftover_mm - 10.0).abs() < 1e-6);
}
