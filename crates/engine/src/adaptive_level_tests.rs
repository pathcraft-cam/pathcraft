//! Adaptive passes on Z-levels on the corpus hemisphere (`corpus/17-hemisphere-r25`): an 8 mm
//! flat end mill with allowances of 0.4 mm. At `heights.step_down` 1.0 and `adaptive.stepover`
//! 0.2 the level at z = −5 failed: "removing the swept material: a boolean operation failed to
//! close a boundary near (15.64, 44.58)". The tool's circle lay nearly on an arc of the level's
//! material (centres 8.8e-7 mm apart), both meeting the next arc at a shallow angle, so the
//! computed crossing came out 1.2e-6 mm from the end where the two meet (`geom::isect`'s
//! `runs_together`). The neighbouring settings are swept around that level.

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus hemisphere roughed level by level with adaptive passes every `step` mm at
/// `stepover`, from a stock box whose top is `top` (mm, the part's frame; the corpus stock's is
/// 36) down to `depth` below it: the plan's error, if any. A lower stock top starts the levels
/// near the one that failed (at 31 mm, z = −5 from the corpus stock top); a level's material
/// is the stock's outline less the part's at its height, so the same height gives the same
/// level.
fn rough(step: f64, stepover: f64, top: f64, depth: f64) -> Result<(), String> {
    let dir = root().join("corpus/17-hemisphere-r25");
    let host = MemHost::default();
    host.0.borrow_mut().insert(
        "h/part.stl".to_owned(),
        std::fs::read(dir.join("part.stl")).unwrap(),
    );
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    job["tools"] = json!([{
        "id": "flat8",
        "tool": {
            "number": 1, "name": "8 mm flat", "cutter": { "kind": "flat", "d": 8 },
            "flute_length": 30, "shank_d": 8, "stickout": 45, "gauge_length": 85,
            "flutes": 3, "center_cutting": true
        }
    }]);
    job["setups"][0]["stock"]["shape"]["box"]["max"][2] = json!(top);
    job["setups"][0]["operations"] = json!([{
        "id": "rough", "tool": "flat8",
        "kind": { "zlevel": { "adaptive": { "stepover": stepover } } },
        "feeds": { "rpm": 18000, "cut": 2700, "plunge": 600 },
        "heights": {
            "bottom": -depth, "step_down": step,
            "allowance_xy": 0.4, "allowance_z": 0.4
        }
    }]);
    host.0.borrow_mut().insert(
        "h/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    let m = Machine::from_json(MACHINE).unwrap();
    let ctx = Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]));
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("h/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .map_err(|e| e.to_string())?;
    pipeline::generate(&ctx, &loaded, None)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The setting that failed, at the level that failed (31 mm) and the levels beside it.
#[test]
fn the_hemisphere_level_that_failed_clears() {
    rough(1.0, 0.2, 33.0, 4.0).unwrap();
}

/// Step-downs and stepovers around the one that failed, over the levels down to the one that
/// failed (z = −5, 2 mm below a stock top of 33 mm) and the first one past it: every level
/// clears. The levels are spread evenly over the depth, so each depth here is a whole number
/// of that step-down's levels, and a level does not depend on the ones around it: deeper ones
/// add nothing. A step-down of 1.25 would plan the levels of 1.0 again (two over 2 mm). The
/// setting that failed itself is the test above.
#[test]
fn neighbouring_settings_clear_around_that_level() {
    for (step, depth) in [(0.8, 2.4), (1.0, 2.0)] {
        for stepover in [0.15, 0.2, 0.25, 0.3] {
            if (step, stepover) == (1.0, 0.2) {
                continue;
            }
            if let Err(e) = rough(step, stepover, 33.0, depth) {
                panic!("step-down {step}, stepover {stepover}: {e}");
            }
        }
    }
}
