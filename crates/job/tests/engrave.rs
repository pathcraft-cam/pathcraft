//! The `engrave` kind in the job format (M5.3): it round-trips, reads a drawing's curves and
//! needs a bottom, and what an engraving cannot have (allowances, leads, a helix entry, a
//! chamfer mill, a 3D part) is refused at its field, never dropped.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn job() -> Value {
    let tool = |id: &str, number: u32, cutter: Value| {
        json!({
            "id": id,
            "tool": {
                "number": number, "name": id, "cutter": cutter,
                "flute_length": 3, "shank_d": 6.35, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        })
    };
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "sign" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            tool("vbit", 1, json!({ "kind": "vbit", "d": 6.35, "angle": 60, "tip_d": 0.1 })),
            tool("chamfer", 2, json!({ "kind": "chamfer", "d": 12.7, "angle": 90, "tip_d": 1 })),
        ],
        "parts": [
            { "id": "drawing", "source": { "path": "sign.dxf", "sha256": "0".repeat(64), "format": "dxf" } },
            { "id": "model", "source": { "path": "sign.stl", "sha256": "0".repeat(64), "format": "stl" } },
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 6] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "verify_part": "model",
            "operations": [{
                "id": "letters",
                "tool": "vbit",
                "kind": { "engrave": {} },
                "geometry": { "part": "drawing", "select": { "curves": [0, 2] } },
                "feeds": { "rpm": 18000, "cut": 600, "plunge": 150 },
                "heights": { "bottom": -0.3, "step_down": 0.15 },
                "linking": { "entry": { "ramp": { "angle": 10 } } }
            }]
        }]
    })
}

fn errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = job();
    edit(&mut v["setups"][0]["operations"][0]);
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

#[test]
fn an_engraving_round_trips() {
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    let op = &j.setups[0].operations[0];
    assert_eq!(op.kind, OpKind::Engrave(Engrave::default()));
    assert_eq!(op.kind.name(), "engrave");
    assert!(!op.kind.needs_solid());
    assert_eq!(op.kind.head(), Head::Spindle);
    let text = j.to_json();
    assert_eq!(Job::from_json(&text, &machines()).unwrap(), j);
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"],
        json!({ "engrave": {} })
    );
    // An unknown parameter is a parse error, never dropped.
    let errs = errors(|op| op["kind"] = json!({ "engrave": { "depth": 0.3 } }));
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].0, code::PARSE);
}

#[test]
fn what_an_engraving_cannot_have_is_refused_at_its_field() {
    let at = |f: &str| format!("/setups/0/operations/0{f}");
    for (edit, want) in [
        (
            ("heights", json!({ "bottom": -0.3, "allowance_xy": 0.1 })),
            (code::UNSUPPORTED, at("/heights/allowance_xy")),
        ),
        (
            ("heights", json!({ "bottom": -0.3, "allowance_z": 0.1 })),
            (code::UNSUPPORTED, at("/heights/allowance_z")),
        ),
        (
            ("heights", json!({})),
            (code::INVALID_VALUE, at("/heights/bottom")),
        ),
        (
            ("linking", json!({ "lead_in": { "arc": { "r": 1 } } })),
            (code::UNSUPPORTED, at("/linking/lead_in")),
        ),
        (
            (
                "linking",
                json!({ "lead_out": { "line": { "length": 1 } } }),
            ),
            (code::UNSUPPORTED, at("/linking/lead_out")),
        ),
        (
            (
                "linking",
                json!({ "entry": { "helix": { "r": 1, "angle": 3 } } }),
            ),
            (code::UNSUPPORTED, at("/linking/entry/helix")),
        ),
        (("tool", json!("chamfer")), (code::UNSUPPORTED, at("/tool"))),
        (
            ("geometry", json!({ "part": "model" })),
            (code::UNSUPPORTED, at("/geometry/part")),
        ),
        (
            (
                "geometry",
                json!({ "part": "drawing", "select": { "faces": [0] } }),
            ),
            (code::UNSUPPORTED, at("/geometry/select")),
        ),
    ] {
        let (field, value) = edit;
        assert_eq!(
            errors(|op| op[field] = value.clone()),
            vec![want.clone()],
            "{field} = {value}"
        );
    }
    // Plunge and ramp entries, a top and a step-down are an engraving's.
    assert_eq!(errors(|op| op["linking"] = json!({})), vec![]);
    assert_eq!(
        errors(|op| op["heights"] = json!({ "top": -1, "bottom": -1.3, "step_down": 0.1 })),
        vec![]
    );
}

/// An engraving projected onto a 3D part (M5.14): `kind.engrave.onto` names the part and the
/// depth below its surface; it round-trips, needs no bottom, and a drawing, an unknown part, a
/// depth not above 0 or a `top` are refused at their fields.
#[test]
fn a_projected_engraving_names_its_part_and_depth() {
    let onto = |op: &mut Value, onto: Value| {
        op["kind"] = json!({ "engrave": { "onto": onto } });
        op["heights"] = json!({});
    };
    let mut v = job();
    onto(
        &mut v["setups"][0]["operations"][0],
        json!({ "part": "model", "depth": 0.2 }),
    );
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let want = Engrave {
        onto: Some(Onto {
            part: "model".to_owned(),
            depth: 0.2,
        }),
    };
    assert_eq!(
        j.setups[0].operations[0].kind,
        OpKind::Engrave(want.clone())
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again.setups[0].operations[0].kind, OpKind::Engrave(want));
    // A bottom is the lowest the tip goes, and a step-down is allowed.
    assert_eq!(
        errors(|op| {
            onto(op, json!({ "part": "model", "depth": 0.2 }));
            op["heights"] = json!({ "bottom": -5, "step_down": 0.1 });
        }),
        vec![]
    );

    let at = |f: &str| format!("/setups/0/operations/0{f}");
    for (value, heights, want) in [
        (
            json!({ "part": "drawing", "depth": 0.2 }),
            json!({}),
            (code::UNSUPPORTED, at("/kind/engrave/onto/part")),
        ),
        (
            json!({ "part": "nowhere", "depth": 0.2 }),
            json!({}),
            (code::UNKNOWN_REFERENCE, at("/kind/engrave/onto/part")),
        ),
        (
            json!({ "part": "model", "depth": 0 }),
            json!({}),
            (code::INVALID_VALUE, at("/kind/engrave/onto/depth")),
        ),
        (
            json!({ "part": "model", "depth": 0.2 }),
            json!({ "top": 1 }),
            (code::UNSUPPORTED, at("/heights/top")),
        ),
    ] {
        assert_eq!(
            errors(|op| {
                onto(op, value.clone());
                op["heights"] = heights.clone();
            }),
            vec![want.clone()],
            "{value} {heights}"
        );
    }
    // An unknown field of `onto` is refused (`deny_unknown_fields`).
    let mut v = job();
    onto(
        &mut v["setups"][0]["operations"][0],
        json!({ "part": "model", "depth": 0.2, "angle": 3 }),
    );
    assert!(Job::from_json(&v.to_string(), &machines()).is_err());
}
