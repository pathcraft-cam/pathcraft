//! M2h.1: a plastic's and a wood's `kind` is optional, and a feed preset without a material is
//! the tool's default (both additive, D27). Old files with a kind on every material and a
//! material on every preset read and write as before; the new forms round-trip in a job and in
//! the tool library; a tool with two defaults is refused at the second one's `material`.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const GRBL: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(GRBL).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn tool(presets: Value) -> Value {
    json!({
        "id": "flat6",
        "tool": {
            "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        },
        "presets": presets
    })
}

fn preset(material: Option<Value>) -> Value {
    let mut p = json!({ "rpm": 12000.0, "cut": 1800.0, "plunge": 500.0, "step_down": 1.5, "step_over": 2.4 });
    if let Some(m) = material {
        p["material"] = m;
    }
    p
}

fn job(material: Value, presets: Value) -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "plate" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [tool(presets)],
        "parts": [],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 10] } },
                "material": material
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "face", "tool": "flat6", "kind": { "facing": {} },
                "heights": { "bottom": 9 },
                "feeds": { "rpm": 12000, "cut": 1800, "plunge": 500 }
            }]
        }]
    })
}

/// The job read and written back, as JSON.
fn round_trip(v: &Value) -> (Job, Value) {
    let j = Job::from_json(&v.to_string(), &machines()).unwrap_or_else(|e| panic!("{e:?}"));
    let out: Value = serde_json::from_str(&j.to_json()).unwrap();
    (j, out)
}

#[test]
fn a_material_kind_is_optional_and_an_absent_one_stays_absent() {
    for (class, ctor) in [
        (
            "wood",
            (|k| Material::Wood { kind: k }) as fn(Option<String>) -> Material,
        ),
        ("plastic", |k| Material::Plastic { kind: k }),
    ] {
        // Without a kind: read as none, written without one.
        let (j, out) = round_trip(&job(json!({ class: {} }), json!([])));
        assert_eq!(j.setups[0].stock.material, ctor(None));
        assert_eq!(out["setups"][0]["stock"]["material"], json!({ class: {} }));
        // With a kind, as every older file: unchanged.
        let (j, out) = round_trip(&job(json!({ class: { "kind": "oak" } }), json!([])));
        assert_eq!(j.setups[0].stock.material, ctor(Some("oak".to_owned())));
        assert_eq!(
            out["setups"][0]["stock"]["material"],
            json!({ class: { "kind": "oak" } })
        );
    }
    // An unknown field beside the kind is still refused.
    let v = job(json!({ "wood": { "kind": "oak", "grain": 1 } }), json!([]));
    assert!(Job::from_json(&v.to_string(), &machines()).is_err());
}

#[test]
fn a_preset_without_a_material_is_the_tools_default() {
    let presets = json!([preset(Some(json!("aluminium"))), preset(None)]);
    let (j, out) = round_trip(&job(json!("aluminium"), presets.clone()));
    let p = &j.tools[0].presets;
    assert_eq!(p[0].material, Some(Material::Aluminium));
    assert_eq!(p[1].material, None);
    assert_eq!(out["tools"][0]["presets"], presets);
    // A preset of a wood without a kind.
    let (j, _) = round_trip(&job(
        json!("aluminium"),
        json!([preset(Some(json!({ "wood": {} })))]),
    ));
    assert_eq!(
        j.tools[0].presets[0].material,
        Some(Material::Wood { kind: None })
    );
}

#[test]
fn a_tool_has_at_most_one_default_preset() {
    let v = job(
        json!("aluminium"),
        json!([preset(None), preset(Some(json!("aluminium"))), preset(None)]),
    );
    let errs = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    let got: Vec<(&str, String)> = errs
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect();
    assert_eq!(
        got,
        vec![(
            code::INVALID_VALUE,
            "/tools/0/presets/2/material".to_owned()
        )]
    );
    assert!(
        errs[0]
            .message
            .contains("preset 0 is already the tool's default")
    );
}

#[test]
fn the_tool_library_takes_the_same_forms() {
    let lib = json!({
        "schema": "pathcraft.tools/1",
        "tools": [tool(json!([
            preset(Some(json!({ "plastic": {} }))),
            preset(Some(json!({ "wood": { "kind": "MDF" } }))),
            preset(None)
        ]))]
    });
    let l = ToolLibrary::from_json(&lib.to_string()).unwrap_or_else(|e| panic!("{e:?}"));
    let p = &l.tools[0].presets;
    assert_eq!(p[0].material, Some(Material::Plastic { kind: None }));
    assert_eq!(p[2].material, None);
    let again: Value = serde_json::from_str(&l.to_json()).unwrap();
    assert_eq!(again["tools"][0]["presets"], lib["tools"][0]["presets"]);
    // Two defaults in a library tool: refused at the second.
    let mut two = lib.clone();
    two["tools"][0]["presets"][0] = preset(None);
    let errs = ToolLibrary::from_json(&two.to_string()).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.location.to_string() == "/tools/0/presets/2/material"),
        "{errs:?}"
    );
}
