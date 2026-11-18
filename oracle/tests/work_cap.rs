//! The work cap of the achievable surface of ball and bull-nose cutters (D72; oracle.md §3,
//! "Cost of the achievable surface"): a comparison that needs more work than its budget leaves
//! the remaining cells without an achievable height, counts them in the report and judges them
//! against the target alone, so a budget that runs out can only lower the coverage and add
//! leftover, never excuse any.

mod common;
use common::*;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::achievable::PROFILE_WORK_CAP;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_sequence;
use pathcraft_oracle::verify_sequence_with_profile_work;
use pathcraft_tool::Cutter;

/// A step: a floor at z = −0.5 for x ∈ [4, 10) and the stock's top (z = 0) for x ∈ [10, 14],
/// over y ∈ [0, 3], closed down to z = −10. The L-shaped outline in XZ, extruded along Y.
fn step_part() -> Mesh {
    let outline = [
        (4.0, -10.0),
        (14.0, -10.0),
        (14.0, 0.0),
        (10.0, 0.0),
        (10.0, -0.5),
        (4.0, -0.5),
    ];
    let n = outline.len() as u32;
    let mut verts = Vec::new();
    for y in [0.0, 3.0] {
        for &(x, z) in &outline {
            verts.push(v(x, y, z));
        }
    }
    // Counter-clockwise in XZ faces −Y: the cap at y = 0 as written, the one at y = 3 turned.
    let cap: [[u32; 3]; 4] = [[0, 1, 4], [0, 4, 5], [1, 2, 3], [1, 3, 4]];
    let mut tris = Vec::new();
    for [a, b, c] in cap {
        tris.push([a, b, c]);
        tris.push([a + n, c + n, b + n]);
    }
    for a in 0..n {
        let b = (a + 1) % n;
        tris.push([a, a + n, b]);
        tris.push([b, a + n, b + n]);
    }
    Mesh::new(verts, tris).unwrap()
}

/// A ball R1 raster of the floor along Y, its last pass against the foot of the wall, where the
/// ball leaves a fillet no ball could remove: leftover the achievable surface excuses.
fn job() -> (Vec<ProgramFile>, VerifyInput) {
    let mut inp = input(step_part(), v(4.0, 0.0, -10.0), v(14.0, 3.0, 0.0));
    let mut t = flat_tool(1, 2.0);
    t.cutter = Cutter::Ball { d: 2.0 };
    inp.tools.insert(1, t);
    // Above the cusps of a 0.5 mm step-over (0.032 mm), so only the fillet is left to excuse.
    inp.expect.scallop_max = 0.05;
    let mut body = vec![
        "G0 X3.525 Y-2".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-0.5 F300".to_owned(),
    ];
    let mut up = true;
    // The ball's side at the wall's top edge (0.5 mm above the tip) is √(1 − 0.25) = 0.866 mm
    // from its axis: the last pass at x = 9.12 clears the wall by 0.014 mm.
    let xs = (7..=18).map(|k| k as f64 * 0.5 + 0.025).chain([9.12]);
    for (k, x) in xs.enumerate() {
        if k > 0 {
            body.push(format!("G1 X{} F1000", f(x)));
        }
        body.push(format!("G1 Y{} F1000", f(if up { 5.0 } else { -2.0 })));
        up = !up;
    }
    body.push("G0 Z5".to_owned());
    let files = vec![ProgramFile {
        name: "program".to_owned(),
        text: text(&program(&body)),
        tool: None,
    }];
    (files, inp)
}

fn skipped(r: &Report) -> u64 {
    r.metrics.achievable_skipped_cells
}

#[test]
fn the_cap_is_the_owners_value() {
    // D72: 2·10¹⁰ offset evaluations.
    assert_eq!(PROFILE_WORK_CAP, 20_000_000_000);
}

#[test]
fn a_job_just_past_its_work_budget_is_reported_with_its_skipped_cells() {
    let (files, inp) = job();
    let full = verify_sequence(&files, &inp);
    assert!(full.pass, "{:?}", blocks(&full));
    assert!(full.metrics.achievable_surface);
    assert_eq!(skipped(&full), 0);
    // The fillet is excused (the last pass stands 0.014 mm off the wall, which costs a few cells).
    assert!(
        full.metrics.coverage_pct > 99.0,
        "{}",
        full.metrics.coverage_pct
    );
    // A budget above the cap is the cap: the same report.
    let over = verify_sequence_with_profile_work(&files, &inp, u64::MAX);
    assert_eq!(over.to_json(), full.to_json());

    // The work this job needs: the smallest budget that leaves no cell out.
    let (mut lo, mut hi) = (0u64, 1u64);
    while skipped(&verify_sequence_with_profile_work(&files, &inp, hi)) > 0 {
        lo = hi;
        hi *= 4;
        assert!(hi < 1 << 40, "the job never fits its budget");
    }
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if skipped(&verify_sequence_with_profile_work(&files, &inp, mid)) > 0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let need = hi;
    assert!(need > 1000, "the job should need real work, needs {need}");
    // At its need the job is judged in full.
    let at = verify_sequence_with_profile_work(&files, &inp, need);
    assert_eq!(at.to_json(), full.to_json());

    // One evaluation short: the cells left out are counted, they are not excused (the fillet
    // there is leftover again), and nothing reads better than the full run.
    let short = verify_sequence_with_profile_work(&files, &inp, need - 1);
    assert!(skipped(&short) >= 1);
    assert!(short.metrics.coverage_pct <= full.metrics.coverage_pct);
    assert!(short.count(code::UNEXPECTED_LEFTOVER) >= full.count(code::UNEXPECTED_LEFTOVER));
    assert_eq!(short.blocking().count(), full.blocking().count());

    // Half the work: much of the fillet is left out, and it shows as lost coverage and as leftover.
    let half = verify_sequence_with_profile_work(&files, &inp, need / 2);
    assert!(skipped(&half) > skipped(&short));
    assert!(half.metrics.coverage_pct < full.metrics.coverage_pct);
    assert!(half.count(code::UNEXPECTED_LEFTOVER) > 0);
    // No budget at all: every cell above its target is left out.
    let none = verify_sequence_with_profile_work(&files, &inp, 0);
    assert!(skipped(&none) >= skipped(&half));
    assert!(none.metrics.coverage_pct <= half.metrics.coverage_pct);
}
