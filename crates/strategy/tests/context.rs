//! Context resolution: stock, WCS origin, part top and safe_z in the workpiece frame.

use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_strategy::Context;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn job(edit: impl Fn(&mut Value)) -> Job {
    let mut v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "p.stl", "sha256": "0".repeat(64), "format": "stl" } }],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "box": { "min": [10, 20, 0], "max": [110, 80, 21] } }, "material": "pcb" },
            "wcs": { "register": "G54", "origin": "stock_top_center" },
            "operations": [{ "id": "op", "tool": "t", "kind": { "facing": {} },
                             "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 } }]
        }]
    });
    edit(&mut v);
    let m = Machine::from_json(MACHINE).unwrap();
    Job::from_json(&v.to_string(), &BTreeMap::from([(m.id.clone(), m)])).unwrap()
}

fn part() -> Aabb3 {
    Aabb3 {
        min: Vec3::new(15.0, 25.0, 0.0),
        max: Vec3::new(105.0, 75.0, 18.0),
    }
}

fn ctx(j: &Job) -> Result<Context, pathcraft_strategy::StrategyError> {
    Context::from_job(j, 0, 0, &|id| (id == "p").then_some(part()))
}

#[test]
fn stock_top_center_origin() {
    let c = ctx(&job(|_| {})).unwrap();
    assert_eq!(
        c.stock,
        Aabb3 {
            min: Vec3::new(-50.0, -30.0, -21.0),
            max: Vec3::new(50.0, 30.0, 0.0)
        }
    );
    assert_eq!(c.part_top, Some(-3.0));
    assert_eq!(c.wcs_origin, Vec3::new(60.0, 50.0, 21.0));
    assert_eq!(c.safe_z, 5.0);
}

#[test]
fn stock_from_part_and_explicit_origin() {
    let c = ctx(&job(|v| {
        v["setups"][0]["stock"]["shape"] = json!({ "from_part": { "part": "p", "offset": 2 } });
        v["setups"][0]["wcs"]["origin"] = json!({ "explicit": [0, 0, 20] });
    }))
    .unwrap();
    assert_eq!(
        c.stock,
        Aabb3 {
            min: Vec3::new(13.0, 23.0, -22.0),
            max: Vec3::new(107.0, 77.0, 0.0)
        }
    );
}

#[test]
fn fixtures_raise_the_default_safe_z() {
    let c = ctx(&job(|v| {
        v["setups"][0]["fixtures"] = json!([{ "name": "clamp", "shape": { "box": { "min": [0, 0, 0], "max": [10, 10, 30] } } }]);
    }))
    .unwrap();
    assert_eq!(c.safe_z, 14.0);
}

#[test]
fn a_low_explicit_safe_z_is_an_error() {
    let e = ctx(&job(|v| {
        v["setups"][0]["clearance"] = json!({ "plane": { "safe_z": 0.5 } })
    }))
    .unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("invalid_value", "/setups/0/clearance/plane/safe_z")
    );
}

#[test]
fn missing_geometry_and_indices_are_errors() {
    let j = job(|_| {});
    assert_eq!(
        Context::from_job(&j, 0, 0, &|_| None).unwrap_err().code,
        "unknown_reference"
    );
    assert_eq!(
        Context::from_job(&j, 3, 0, &|_| None).unwrap_err().pointer,
        "/setups"
    );
    assert_eq!(
        Context::from_job(&j, 0, 9, &|_| None).unwrap_err().pointer,
        "/setups/0/operations"
    );
}
