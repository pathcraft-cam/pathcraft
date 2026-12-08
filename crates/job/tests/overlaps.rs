//! `geometry.overlaps` (D97): `refuse` by default and left out of the file then; `join` is
//! refused as `unsupported` at the field by every operation until the strategies read it, and
//! by those that follow curves or read no drawing for good, never ignored.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

/// A drawing cut by one operation of `kind` with `tool` (an end mill or a V-bit).
fn job(kind: Value, tool: &str, overlaps: Option<&str>) -> Value {
    let mut geometry = json!({ "part": "drawing" });
    if let Some(o) = overlaps {
        geometry["overlaps"] = json!(o);
    }
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "letters" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            { "id": "flat", "tool": {
                "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 10, "shank_d": 3, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true } },
            { "id": "vbit", "tool": {
                "number": 2, "name": "vbit",
                "cutter": { "kind": "vbit", "d": 6.35, "angle": 60, "tip_d": 0.1 },
                "flute_length": 3, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true } }
        ],
        "parts": [
            { "id": "drawing", "source": { "path": "letters.svg", "sha256": "0".repeat(64), "format": "svg" } }
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 6] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op",
                "tool": tool,
                "kind": kind,
                "geometry": geometry,
                "feeds": { "rpm": 18000, "cut": 600, "plunge": 150 },
                "heights": { "bottom": -1, "step_down": 0.5 }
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

#[test]
fn refuse_is_the_default_and_is_not_written() {
    let j = Job::from_json(
        &job(json!({ "pocket": {} }), "flat", None).to_string(),
        &machines(),
    )
    .unwrap();
    assert_eq!(
        j.setups[0].operations[0].geometry.overlaps,
        Overlaps::Refuse
    );
    assert!(!j.to_json().contains("overlaps"));
    let j = Job::from_json(
        &job(json!({ "pocket": {} }), "flat", Some("refuse")).to_string(),
        &machines(),
    )
    .unwrap();
    assert!(!j.to_json().contains("overlaps"));
}

#[test]
fn join_round_trips_in_the_geometry() {
    let g: GeometrySel =
        serde_json::from_value(json!({ "part": "drawing", "overlaps": "join" })).unwrap();
    assert_eq!(g.overlaps, Overlaps::Join);
    let again: GeometrySel = serde_json::from_value(serde_json::to_value(&g).unwrap()).unwrap();
    assert_eq!(again, g);
}

/// Until the strategies read `join` (D97), every operation refuses it, the ones that read
/// regions included: a job never asks for a reading the program does not make.
#[test]
fn join_is_refused_until_the_strategies_read_it() {
    let at = "/setups/0/operations/0/geometry/overlaps".to_string();
    for (kind, tool) in [
        (json!({ "pocket": {} }), "flat"),
        (json!({ "adaptive": {} }), "flat"),
        (json!({ "profile": {} }), "flat"),
        (json!({ "profile": { "side": "inside" } }), "flat"),
    ] {
        let v = job(kind.clone(), tool, Some("join"));
        let e = Job::from_json(&v.to_string(), &machines()).expect_err("refused");
        assert!(
            e.iter().any(|d| d.code == code::UNSUPPORTED
                && d.location.to_string() == at
                && d.message.contains("not implemented yet")),
            "{kind}: {e:?}"
        );
        // Without `join` the same operation is valid.
        assert!(errors(&job(kind.clone(), tool, None)).is_empty(), "{kind}");
    }
}

#[test]
fn join_is_unsupported_where_curves_are_followed() {
    let at = "/setups/0/operations/0/geometry/overlaps".to_string();
    for (kind, tool) in [
        (json!({ "profile": { "side": "on" } }), "flat"),
        (json!({ "engrave": {} }), "vbit"),
        (json!({ "vcarve": {} }), "vbit"),
        (json!({ "drill": {} }), "flat"),
    ] {
        let e = errors(&job(kind.clone(), tool, Some("join")));
        assert!(
            e.contains(&(code::UNSUPPORTED, at.clone())),
            "{kind}: {e:?}"
        );
        // Without `join` the same operation has no error at the field.
        let e = errors(&job(kind.clone(), tool, None));
        assert!(!e.iter().any(|(_, l)| *l == at), "{kind}: {e:?}");
    }
}

#[test]
fn an_unknown_overlaps_value_is_refused() {
    assert!(!errors(&job(json!({ "pocket": {} }), "flat", Some("merge"))).is_empty());
}
