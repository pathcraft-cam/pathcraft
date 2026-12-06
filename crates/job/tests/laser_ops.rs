//! The laser operations in the job format (M5.13): `laser_line` and `laser_fill` parse with
//! their defaults and round trip, work with the laser head, and are validated at their fields;
//! no field of a cutter's is dropped silently (a spindle speed, a depth, a lead, a ramp, a
//! keep-down link); a machine without a laser, a power outside the laser's or the machine's
//! range, and a setup that mixes heads or lasers are refused at their place.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const LASER_MACHINE: &str = include_str!("../../../machines/generic-grbl-dc-laser-400x400.json");
const PLAIN_MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machines() -> BTreeMap<String, Machine> {
    [LASER_MACHINE, PLAIN_MACHINE]
        .iter()
        .map(|t| {
            let m = Machine::from_json(t).unwrap();
            (m.id.clone(), m)
        })
        .collect()
}

/// A sheet with a drawing, burnt by the diode (power 0.05 to 0.9): a line, then a fill.
fn job() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "sign" },
        "machine": { "ref": { "id": "generic-grbl-dc-laser-400x400" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "lasers": [
            { "id": "diode", "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20,
                                        "power_min": 0.05, "power_max": 0.9 } },
            { "id": "co2", "laser": { "name": "40 W tube", "spot_d": 0.1, "focus_distance": 10 } }
        ],
        "parts": [{ "id": "sign", "source": { "path": "sign.dxf", "sha256": "0".repeat(64), "format": "dxf" } }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 3] } },
                "material": { "wood": { "kind": "plywood" } }
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [
                {
                    "id": "line",
                    "tool": "diode",
                    "kind": { "laser_line": { "power": 0.5 } },
                    "feeds": { "rpm": 0, "cut": 1500, "plunge": 300 }
                },
                {
                    "id": "fill",
                    "tool": "diode",
                    "kind": { "laser_fill": { "power": 0.3 } },
                    "feeds": { "rpm": 0, "cut": 2000, "plunge": 300 }
                }
            ]
        }]
    })
}

fn errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = job();
    edit(&mut v);
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

fn one(edit: impl Fn(&mut Value), code: &'static str, at: &str) {
    let errs = errors(edit);
    assert_eq!(errs, vec![(code, at.to_owned())]);
}

#[test]
fn laser_operations_parse_with_their_defaults_and_round_trip() {
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    let ops = &j.setups[0].operations;
    assert_eq!(
        ops[0].kind,
        OpKind::LaserLine(LaserLine {
            power: 0.5,
            passes: 1,
            focus_step: 0.0
        })
    );
    assert_eq!(
        ops[1].kind,
        OpKind::LaserFill(LaserFill {
            power: 0.3,
            spacing: None,
            angle: 0.0,
            overscan: LASER_OVERSCAN
        })
    );
    for op in ops {
        assert_eq!(op.kind.head(), Head::Laser);
        assert_eq!(j.operation_head_problem(op), None);
        assert_eq!(j.operation_cutter_problem(op), None);
        assert!(!op.kind.needs_solid());
    }
    assert_eq!(
        (ops[0].kind.name(), ops[1].kind.name()),
        ("laser_line", "laser_fill")
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    // Defaults are not written back.
    let v: Value = serde_json::from_str(&j.to_json()).unwrap();
    let kind = &v["setups"][0]["operations"][0]["kind"]["laser_line"];
    assert_eq!(kind, &json!({ "power": 0.5, "passes": 1 }));
    // Every field set.
    let full =
        json!({ "laser_fill": { "power": 0.4, "spacing": 0.15, "angle": 45.0, "overscan": 0.0 } });
    let mut v = job();
    v["setups"][0]["operations"][1]["kind"] = full.clone();
    v["setups"][0]["operations"][0]["kind"] =
        json!({ "laser_line": { "power": 0.9, "passes": 3, "focus_step": 0.5 } });
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let back: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(back["setups"][0]["operations"][1]["kind"], full);
}

#[test]
fn laser_fields_are_validated_at_their_place() {
    let line = "/setups/0/operations/0";
    let fill = "/setups/0/operations/1";
    for p in [0.0, -0.1, 1.5] {
        one(
            |v| v["setups"][0]["operations"][0]["kind"]["laser_line"]["power"] = json!(p),
            code::INVALID_VALUE,
            &format!("{line}/kind/laser_line/power"),
        );
    }
    // Above the diode's power_max 0.9.
    one(
        |v| v["setups"][0]["operations"][1]["kind"]["laser_fill"]["power"] = json!(0.95),
        code::INVALID_VALUE,
        &format!("{fill}/kind/laser_fill/power"),
    );
    one(
        |v| v["setups"][0]["operations"][0]["kind"]["laser_line"]["passes"] = json!(0),
        code::INVALID_VALUE,
        &format!("{line}/kind/laser_line/passes"),
    );
    one(
        |v| v["setups"][0]["operations"][0]["kind"]["laser_line"]["focus_step"] = json!(-1),
        code::INVALID_VALUE,
        &format!("{line}/kind/laser_line/focus_step"),
    );
    one(
        |v| v["setups"][0]["operations"][1]["kind"]["laser_fill"]["spacing"] = json!(0),
        code::INVALID_VALUE,
        &format!("{fill}/kind/laser_fill/spacing"),
    );
    one(
        |v| v["setups"][0]["operations"][1]["kind"]["laser_fill"]["overscan"] = json!(-2),
        code::INVALID_VALUE,
        &format!("{fill}/kind/laser_fill/overscan"),
    );
}

#[test]
fn a_cutters_fields_on_a_laser_operation_are_refused_never_dropped() {
    let line = "/setups/0/operations/0";
    one(
        |v| v["setups"][0]["operations"][0]["feeds"]["rpm"] = json!(18000),
        code::UNSUPPORTED,
        &format!("{line}/feeds/rpm"),
    );
    for name in ["ramp", "lead"] {
        one(
            |v| v["setups"][0]["operations"][0]["feeds"][name] = json!(500),
            code::UNSUPPORTED,
            &format!("{line}/feeds/{name}"),
        );
    }
    for name in ["bottom", "step_down", "allowance_xy", "allowance_z"] {
        one(
            |v| v["setups"][0]["operations"][0]["heights"] = json!({ name: 0.5 }),
            code::UNSUPPORTED,
            &format!("{line}/heights/{name}"),
        );
    }
    // The focus height is `top`.
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["heights"] = json!({ "top": 1 })),
        vec![]
    );
    one(
        |v| {
            v["setups"][0]["operations"][0]["linking"] =
                json!({ "lead_in": { "line": { "length": 2 } } })
        },
        code::UNSUPPORTED,
        &format!("{line}/linking/lead_in"),
    );
    one(
        |v| {
            v["setups"][0]["operations"][0]["linking"] =
                json!({ "entry": { "ramp": { "angle": 5 } } })
        },
        code::UNSUPPORTED,
        &format!("{line}/linking/entry"),
    );
    one(
        |v| v["setups"][0]["operations"][0]["linking"] = json!({ "retract": "keep_down" }),
        code::UNSUPPORTED,
        &format!("{line}/linking/retract"),
    );
    // Feeds stay within the machine's.
    one(
        |v| v["setups"][0]["operations"][0]["feeds"]["cut"] = json!(9000),
        code::INVALID_VALUE,
        &format!("{line}/feeds/cut"),
    );
}

#[test]
fn a_machine_without_a_laser_or_a_narrow_range_is_refused() {
    let errs = errors(|v| v["machine"] = json!({ "ref": { "id": "generic-grbl-300x300" } }));
    assert_eq!(
        errs,
        vec![
            (code::UNSUPPORTED, "/setups/0/operations/0/tool".to_owned()),
            (code::UNSUPPORTED, "/setups/0/operations/1/tool".to_owned())
        ]
    );
    // The machine's own range, inline.
    let mut m: Value = serde_json::from_str(LASER_MACHINE).unwrap();
    m["laser"]["power_max"] = json!(0.4);
    one(
        |v| v["machine"] = json!({ "inline": m.clone() }),
        code::INVALID_VALUE,
        "/setups/0/operations/0/kind/laser_line/power",
    );
}

#[test]
fn a_setup_works_with_one_head_and_one_laser() {
    // A facing after the laser work.
    let errs = errors(|v| {
        let ops = v["setups"][0]["operations"].as_array_mut().unwrap();
        ops.push(json!({
            "id": "face", "tool": "flat6", "kind": { "facing": {} },
            "feeds": { "rpm": 10000, "cut": 1200, "plunge": 300 }, "heights": { "bottom": 2.5 }
        }));
    });
    assert_eq!(
        errs,
        vec![(code::UNSUPPORTED, "/setups/0/operations/2/kind".to_owned())]
    );
    // The second operation with the other laser.
    one(
        |v| {
            v["setups"][0]["operations"][1]["tool"] = json!("co2");
        },
        code::UNSUPPORTED,
        "/setups/0/operations/1/tool",
    );
    // A laser operation given a cutter: the head's problem, once.
    let errs = errors(|v| v["setups"][0]["operations"][0]["tool"] = json!("flat6"));
    assert!(
        errs.contains(&(code::UNSUPPORTED, "/setups/0/operations/0/tool".to_owned())),
        "{errs:?}"
    );
    assert_eq!(
        errs.iter()
            .filter(|e| e.1 == "/setups/0/operations/0/tool")
            .count(),
        1,
        "{errs:?}"
    );
}
