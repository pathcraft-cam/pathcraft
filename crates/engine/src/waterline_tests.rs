//! Waterline finishing (M3.8) end to end as a `waterline` operation (M3.10): the job generated,
//! posted and judged by the oracle as `job.run` does, on a hemisphere on a block (the Z-level
//! test's part, smaller: the oracle's sweep of a rounded cutter over thousands of short moves
//! takes most of the time), with each cutter, the ball with arc lead-ins.

use crate::zlevel_tests::assert_passes;
use crate::zlevel_tests::check;
use crate::zlevel_tests::dome;
use crate::zlevel_tests::mesh_job;
use serde_json::Value;
use serde_json::json;

/// Runs a waterline with `cutter` on the dome down to `bottom` (the block top is 7 mm below the
/// stock top, the WCS's zero) and checks that it passes with no gouge in `chains` loops.
fn passes(cutter: Value, linking: Value, bottom: f64, chains: usize) {
    let stl = pathcraft_mesh::stl::write_binary(&dome(6.0, 4.0, 10.0, 64, 16));
    let job = mesh_job(
        &stl,
        [-10.0, -10.0, 0.0],
        [10.0, 10.0, 11.0],
        cutter.clone(),
        json!([{
            "id": "finish", "tool": "finisher", "kind": { "waterline": {} },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
            "heights": { "step_down": 3, "bottom": bottom },
            "linking": linking
        }]),
    );
    let checked = check(stl, job);
    assert_eq!(checked.generated.summaries[0].chains, chains, "{cutter}");
    assert_passes(checked.judged.report());
}

// The levels down to the block top: one step below the dome's top, the block top and the block
// top's own level (its height plus the margin); the bull-nose (the oracle's slowest sweep) has
// the first only. On the block top's height the block blocks the tool; a flat end
// mill then reaches its radius beyond the block, outside the stock, and has no loop there, a
// rounded one only its corner's reach, and runs round the block's edge.

#[test]
fn waterline_with_a_ball_and_arc_lead_ins_passes_the_oracle() {
    passes(
        json!({ "kind": "ball", "d": 6 }),
        json!({ "lead_in": { "arc": { "r": 2 } } }),
        -7.0,
        3,
    );
}

#[test]
fn waterline_with_a_flat_end_mill_passes_the_oracle() {
    passes(json!({ "kind": "flat", "d": 6 }), json!({}), -7.0, 2);
}

#[test]
fn waterline_with_a_bull_nose_passes_the_oracle() {
    passes(
        json!({ "kind": "bull", "d": 6, "r": 1 }),
        json!({}),
        -4.0,
        1,
    );
}
