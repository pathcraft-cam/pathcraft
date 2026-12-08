//! Adaptive passes on Z-levels over the whole corpus hemisphere (`corpus/17-hemisphere-r25`):
//! an 8 mm flat end mill with allowances of 0.4 mm from the corpus stock (top 36, 26 mm deep).
//! At `adaptive.stepover` 0.15 and `heights.step_down` 1.0 the plan failed: "the material the
//! levels left: offsetting failed to close a curve near (13.06, 9.28)". Shrinking the material a
//! level left by 0.005 mm kept, as a needle 5.3e-7 mm long, the overlap of a line's and an
//! arc's raw offsets at a nearly straight corner, and growing that curve by 0.01 mm could not
//! close it (`pathcraft_geom`'s offset, its corner cuts).

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus hemisphere roughed level by level with adaptive passes every `step` mm at
/// `stepover`, from the corpus stock down to the block: the plan's error, if any.
fn rough(step: f64, stepover: f64) -> Result<(), String> {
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
    job["setups"][0]["operations"] = json!([{
        "id": "rough", "tool": "flat8",
        "kind": { "zlevel": { "adaptive": { "stepover": stepover } } },
        "feeds": { "rpm": 18000, "cut": 2700, "plunge": 600 },
        "heights": {
            "bottom": -26, "step_down": step,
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

/// The setting that failed, over the whole hemisphere.
#[test]
fn the_hemisphere_roughs_at_the_stepover_that_failed() {
    rough(1.0, 0.15).unwrap();
}

/// The settings around the one that failed, over the whole hemisphere (each takes one to three
/// minutes): `cargo test --release -p pathcraft-engine hemisphere_settings -- --ignored`.
/// Step-down 0.5 at stepover 0.15 is left out: growing back a level's material that the
/// offset left touching itself fails there (docs/roadmap.md, Open). Stepovers 0.2 and 0.25 need the boolean fix
/// of the `chore-adaptive-level-boolean` branch.
#[test]
#[ignore = "slow: five whole-hemisphere plans"]
fn hemisphere_settings_around_the_one_that_failed() {
    for (stepover, step) in [
        (0.15, 1.0),
        (0.2, 0.5),
        (0.2, 1.0),
        (0.25, 0.5),
        (0.25, 1.0),
    ] {
        if let Err(e) = rough(step, stepover) {
            panic!("stepover {stepover}, step-down {step}: {e}");
        }
    }
}
