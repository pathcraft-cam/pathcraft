//! A setup's declared regions (`verify_ignore`, D141): they round-trip, and a polygon of fewer
//! than three points, with a non-finite coordinate or crossing itself, a non-finite top, or a
//! region in a setup that does not cut along +Z is refused at its pointer.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn job(regions: Value) -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "plate" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "flat6", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [
            { "id": "plate", "source": { "path": "plate.svg", "sha256": "0".repeat(64), "format": "svg" } },
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 100, 10] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "verify_ignore": regions,
            "operations": [{
                "id": "rough",
                "tool": "flat6",
                "kind": { "pocket": {} },
                "geometry": { "part": "plate" },
                "feeds": { "rpm": 12000, "cut": 800, "plunge": 200 },
                "heights": { "bottom": -5, "step_down": 1 }
            }]
        }]
    })
}

fn errors(v: &Value) -> Vec<(&'static str, String)> {
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

const AT: &str = "/setups/0/verify_ignore";

#[test]
fn declared_regions_round_trip() {
    let v = job(json!([
        { "polygon": [[0, 0], [100, 0], [100, 10], [0, 10]], "top": -2 },
        { "polygon": [[0, 90], [100, 90], [50, 100]] }
    ]));
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let r = &j.setups[0].verify_ignore;
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].top, Some(-2.0));
    assert_eq!(r[1].top, None);
    assert_eq!(
        r[1].polygon,
        vec![[0.0, 90.0], [100.0, 90.0], [50.0, 100.0]]
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    // None declared: the field is left out of the file.
    let j = Job::from_json(&job(json!([])).to_string(), &machines()).unwrap();
    assert!(!j.to_json().contains("verify_ignore"));
}

#[test]
fn a_bad_polygon_is_refused_at_its_pointer() {
    let cases = [
        (
            json!([{ "polygon": [[0, 0], [1, 0]] }]),
            format!("{AT}/0/polygon"),
        ),
        (json!([{ "polygon": [] }]), format!("{AT}/0/polygon")),
        (
            json!([{ "polygon": [[0, 0], [1, 0], [1, 1]] }, { "polygon": [[0, 0], [1, 1], [1, 0], [0, 1]] }]),
            format!("{AT}/1/polygon"),
        ),
        (
            json!([{ "polygon": [[0, 0], [1, 0], [2, 0]] }]),
            format!("{AT}/0/polygon"),
        ),
    ];
    for (regions, at) in cases {
        let e = errors(&job(regions.clone()));
        assert_eq!(e, vec![("invalid_value", at)], "{regions}");
    }
}

#[test]
fn a_non_finite_number_is_refused_at_its_pointer() {
    // JSON has no NaN or infinity; a job built in code can hold them.
    let v = job(json!([{ "polygon": [[0, 0], [1, 0], [1, 1]] }]));
    let ok = Job::from_json(&v.to_string(), &machines()).unwrap();
    let at = |j: &Job| -> Vec<(&'static str, String)> {
        j.validate(&machines())
            .iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect()
    };
    let mut j = ok.clone();
    j.setups[0].verify_ignore[0].polygon[1] = [f64::INFINITY, 0.0];
    assert_eq!(at(&j), vec![("invalid_value", format!("{AT}/0/polygon/1"))]);
    let mut j = ok.clone();
    j.setups[0].verify_ignore[0].polygon[2] = [1.0, f64::NAN];
    assert_eq!(at(&j), vec![("invalid_value", format!("{AT}/0/polygon/2"))]);
    let mut j = ok;
    j.setups[0].verify_ignore[0].top = Some(f64::NAN);
    assert_eq!(at(&j), vec![("invalid_value", format!("{AT}/0/top"))]);
}

#[test]
fn a_region_needs_a_setup_cut_along_z() {
    let mut v = job(json!([{ "polygon": [[0, 0], [1, 0], [1, 1]] }]));
    v["setups"][0]["operations"][0]["tool_axis"] = json!({ "fixed": [0, 1, 0] });
    let e = errors(&v);
    assert!(
        e.contains(&("unsupported_axis_mode", AT.to_owned())),
        "{e:?}"
    );
}

/// A polygon of 10⁵ points (a comb whose teeth run up from a base) validates in bounded time:
/// the crossing search goes through a spatial grid, not every pair of edges. The same comb with
/// one tooth bent across its neighbour is refused.
#[test]
fn a_polygon_of_a_hundred_thousand_points_is_checked_quickly() {
    let teeth = 25_000;
    let comb = |bent: Option<usize>| -> Vec<Value> {
        let mut p = Vec::with_capacity(4 * teeth);
        for k in 0..teeth {
            let x = 2.0 * k as f64;
            let lean = if bent == Some(k) { 2.5 } else { 0.0 };
            p.push(json!([x, 0.0]));
            p.push(json!([x + lean, 10.0]));
            p.push(json!([x + 1.0 + lean, 10.0]));
            p.push(json!([x + 1.0, 1.0]));
        }
        // Round the base back to the start.
        p.push(json!([2.0 * teeth as f64, 1.0]));
        p.push(json!([2.0 * teeth as f64, -1.0]));
        p.push(json!([0.0, -1.0]));
        p
    };
    let start = std::time::Instant::now();
    assert_eq!(errors(&job(json!([{ "polygon": comb(None) }]))), vec![]);
    let e = errors(&job(json!([{ "polygon": comb(Some(500)) }])));
    assert_eq!(e, vec![("invalid_value", format!("{AT}/0/polygon"))]);
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
