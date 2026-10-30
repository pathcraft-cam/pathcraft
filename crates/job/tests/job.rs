//! Job files: parsing, round trips, validation pointers and the M0 multi-axis readiness
//! criteria (roadmap M0: `tool_axis: Indexed` and rotary workholding return
//! `unsupported_axis_mode` at the right JSON pointer).

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn library() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn base() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": { "path": "part.stl", "sha256": "0".repeat(64), "format": "stl" }
        }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op-1",
                "tool": "flat6",
                "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "heights": { "bottom": 20 }
            }]
        }]
    })
}

fn parse(v: &Value) -> Result<Job, Vec<DataError>> {
    Job::from_json(&v.to_string(), &library())
}

/// (code, pointer) of every error.
fn errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = base();
    edit(&mut v);
    match parse(&v) {
        Ok(_) => vec![],
        Err(es) => es
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

fn one(code: &'static str, pointer: &str) -> Vec<(&'static str, String)> {
    vec![(code, pointer.to_owned())]
}

#[test]
fn the_sample_machine_is_valid() {
    assert_eq!(library().len(), 1);
}

#[test]
fn a_facing_job_parses_with_defaults() {
    let job = parse(&base()).unwrap();
    let op = &job.setups[0].operations[0];
    assert_eq!(op.tool_axis, ToolAxis::Fixed([0.0, 0.0, 1.0]));
    assert!(op.enabled);
    assert_eq!(
        op.kind,
        OpKind::Facing(Facing {
            stepover: 0.6,
            pattern: FacingPattern::Zigzag,
            angle: 0.0,
            overrun: None
        })
    );
    assert_eq!(job.setups[0].workholding, Workholding::Table);
    assert_eq!(
        job.setups[0].clearance,
        Clearance::Plane {
            clearance_z: None,
            safe_z: None
        }
    );
    assert_eq!(job.parts[0].units_in_file, Units::Mm);
    assert!(job.resolve_machine(&library()).is_some());
}

#[test]
fn writing_is_deterministic_and_round_trips() {
    let job = parse(&base()).unwrap();
    let text = job.to_json();
    let again = Job::from_json(&text, &library()).unwrap();
    assert_eq!(again, job);
    assert_eq!(again.to_json(), text);
    // Numbers round-trip exactly (float_roundtrip).
    let mut v = base();
    v["setups"][0]["stock"]["shape"]["box"]["max"][2] = json!(21.000000000000004);
    let job = parse(&v).unwrap();
    let again = Job::from_json(&job.to_json(), &library()).unwrap();
    assert_eq!(again, job);
}

/// Ball and bull-nose end mills read, write and validate in a job (roadmap M3.2).
#[test]
fn ball_and_bull_nose_cutters_round_trip_and_are_validated() {
    for (cutter, read) in [
        (
            json!({ "kind": "ball", "d": 6 }),
            pathcraft_tool::Cutter::Ball { d: 6.0 },
        ),
        (
            json!({ "kind": "bull", "d": 6, "r": 1.5 }),
            pathcraft_tool::Cutter::Bull { d: 6.0, r: 1.5 },
        ),
    ] {
        let mut v = base();
        v["tools"][0]["tool"]["cutter"] = cutter;
        let job = parse(&v).unwrap();
        assert_eq!(job.tools[0].tool.cutter, read);
        let text = job.to_json();
        let again = Job::from_json(&text, &library()).unwrap();
        assert_eq!(again, job);
        assert_eq!(again.to_json(), text);
    }
    let bull = |r: Value| {
        move |v: &mut Value| {
            v["tools"][0]["tool"]["cutter"] = json!({ "kind": "bull", "d": 6, "r": r.clone() });
        }
    };
    for r in [json!(0), json!(-1), json!(3), json!(4)] {
        assert_eq!(
            errors(bull(r)),
            one("invalid_value", "/tools/0/tool/cutter/r")
        );
    }
    assert_eq!(
        errors(|v| {
            bull(json!(2))(v);
            v["tools"][0]["tool"]["measured_d"] = json!(4);
        }),
        one("invalid_value", "/tools/0/tool/measured_d")
    );
    assert_eq!(
        errors(|v| v["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 0 })),
        one("invalid_value", "/tools/0/tool/cutter/d")
    );
    // A missing corner radius, or one on a ball, does not read.
    for cutter in [
        json!({ "kind": "bull", "d": 6 }),
        json!({ "kind": "ball", "d": 6, "r": 1 }),
    ] {
        let mut v = base();
        v["tools"][0]["tool"]["cutter"] = cutter;
        assert!(parse(&v).is_err());
    }
}

#[test]
fn an_inline_machine_works_and_is_validated() {
    let machine: Value = serde_json::from_str(MACHINE).unwrap();
    assert_eq!(
        errors(|v| v["machine"] = json!({ "inline": machine.clone() })),
        vec![]
    );
    let mut bad = machine.clone();
    bad["feeds"]["rapid_estimate"] = json!(0);
    assert_eq!(
        errors(|v| v["machine"] = json!({ "inline": bad.clone() })),
        one("invalid_value", "/machine/inline/feeds/rapid_estimate")
    );
}

#[test]
fn multi_axis_readiness_tool_axis_indexed() {
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "indexed": { "joints": { "A": 90 } } })),
        one(
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/indexed"
        )
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] = json!({ "fixed": [1, 0, 0] })),
        one(
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/fixed"
        )
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "wrapped": { "joint": "A" } })),
        one(
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/wrapped"
        )
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "simultaneous": { "policy": "x" } })),
        one(
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/simultaneous"
        )
    );
}

#[test]
fn multi_axis_readiness_rotary_workholding() {
    assert_eq!(
        errors(|v| v["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } })),
        one("unsupported_axis_mode", "/setups/0/workholding/rotary")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["clearance"] =
            json!({ "cylinder": { "clearance_r": 30, "safe_r": 35 } })),
        one("unsupported_axis_mode", "/setups/0/clearance/cylinder")
    );
    assert_eq!(
        errors(
            |v| v["setups"][0]["stock"]["shape"] = json!({ "cylinder": { "axis": [1, 0, 0], "center": [0, 0, 0], "radius": 20, "length": 100 } })
        ),
        one("unsupported_axis_mode", "/setups/0/stock/shape/cylinder")
    );
    // A tilted workpiece frame tilts the tool axis; a turn about Z does not, but is not built yet.
    assert_eq!(
        errors(|v| v["setups"][0]["wcs"]["orientation"] = json!([[1, 0, 0], [0, 0, -1], [0, 1, 0]])),
        one("unsupported_axis_mode", "/setups/0/wcs/orientation")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["wcs"]["orientation"] = json!([[0, -1, 0], [1, 0, 0], [0, 0, 1]])),
        one("unsupported", "/setups/0/wcs/orientation")
    );
}

#[test]
fn references_ids_and_values_are_checked() {
    assert_eq!(
        errors(|v| v["machine"] = json!({ "ref": { "id": "nope" } })),
        one("unknown_reference", "/machine/ref/id")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool"] = json!("nope")),
        one("unknown_reference", "/setups/0/operations/0/tool")
    );
    assert_eq!(
        errors(|v| {
            let t = v["tools"][0].clone();
            v["tools"].as_array_mut().unwrap().push(t);
        }),
        vec![
            ("duplicate_id", "/tools/1/id".to_owned()),
            ("duplicate_id", "/tools/1/tool/number".to_owned())
        ]
    );
    assert_eq!(
        errors(|v| v["tools"][0]["tool"]["holder"] =
            json!([{ "z0": 25, "z1": 40, "d0": 20, "d1": 30 }])),
        one("invalid_value", "/tools/0/tool/holder/0/z0")
    );
    assert_eq!(
        errors(|v| v["tools"][0]["tool"]["cutter"]["d"] = json!(-6)),
        one("invalid_value", "/tools/0/tool/cutter/d")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["kind"]["facing"]["stepover"] = json!(1.5)),
        one(
            "invalid_value",
            "/setups/0/operations/0/kind/facing/stepover"
        )
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["feeds"]["cut"] = json!(9000)),
        one("invalid_value", "/setups/0/operations/0/feeds/cut")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["feeds"]["rpm"] = json!(1000)),
        one("invalid_value", "/setups/0/operations/0/feeds/rpm")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["stock"]["shape"]["box"]["max"][1] = json!(0)),
        one("invalid_value", "/setups/0/stock/shape/box/max")
    );
    // STEP (M3.5, native builds) and 3MF (M3.4) parts are read.
    assert_eq!(
        errors(|v| v["parts"][0]["source"]["format"] = json!("step")),
        vec![]
    );
    assert_eq!(
        errors(|v| v["parts"][0]["source"]["format"] = json!("3mf")),
        vec![]
    );
    assert_eq!(
        errors(|v| v["parts"][0]["source"]["sha256"] = json!("ABC")),
        one("invalid_value", "/parts/0/source/sha256")
    );
    // A mirror is a valid placement (D43); a singular transform is not.
    assert_eq!(
        errors(|v| v["parts"][0]["transform"] = json!([[-1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0]])),
        vec![]
    );
    assert_eq!(
        errors(|v| v["parts"][0]["transform"] = json!([[1, 0, 0, 0], [0, 0, 0, 0], [0, 0, 1, 0]])),
        one("invalid_value", "/parts/0/transform")
    );
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["linking"] =
            json!({ "entry": { "ramp": { "angle": 0 } } })),
        one(
            "invalid_value",
            "/setups/0/operations/0/linking/entry/ramp/angle"
        )
    );
    assert_eq!(
        errors(
            |v| v["setups"][0]["operations"][0]["geometry"] = json!({ "select": { "faces": [1] } })
        ),
        one("unsupported", "/setups/0/operations/0/geometry/select")
    );
}

/// A drawing part and one 2D operation of `kind` on it.
fn planar(kind: Value) -> Value {
    let mut v = base();
    v["parts"][0] = json!({
        "id": "plate",
        "source": { "path": "plate.dxf", "sha256": "0".repeat(64), "format": "dxf" }
    });
    v["setups"][0]["operations"][0]["kind"] = kind;
    v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": 15 });
    v
}

fn planar_errors(kind: Value, edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = planar(kind);
    edit(&mut v);
    match parse(&v) {
        Ok(_) => vec![],
        Err(es) => es
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

#[test]
fn profile_pocket_and_drill_parse_with_defaults() {
    let op = |v: &Value| parse(v).unwrap().setups[0].operations[0].kind.clone();
    assert_eq!(
        op(&planar(json!({ "profile": {} }))),
        OpKind::Profile(Profile::default())
    );
    assert_eq!(
        op(&planar(json!({ "pocket": {} }))),
        OpKind::Pocket(Pocket {
            stepover: 0.4,
            pattern: PocketPattern::Offset,
            angle: 0.0,
            direction: CutDirection::Climb
        })
    );
    assert_eq!(
        op(&planar(json!({ "drill": {} }))),
        OpKind::Drill(Drill::default())
    );
    let full = planar(json!({ "profile": {
        "side": "inside", "direction": "conventional",
        "tabs": { "count": 4, "width": 5, "height": 1.5 }
    }}));
    let job = parse(&full).unwrap();
    assert_eq!(
        parse(&serde_json::from_str(&job.to_json()).unwrap()).unwrap(),
        job
    );
    let drill = planar(json!({ "drill": {
        "cycle": { "peck": { "depth": 2 } }, "diameters": [3, 6.5], "clearance": 1
    }}));
    let OpKind::Drill(d) = op(&drill) else {
        panic!()
    };
    assert_eq!(
        (d.cycle, d.diameters, d.clearance),
        (DrillKind::Peck { depth: 2.0 }, Some([3.0, 6.5]), Some(1.0))
    );
    for sel in [json!({ "curves": [0, 2] }), json!({ "regions": [1] })] {
        let mut v = planar(json!({ "pocket": {} }));
        v["setups"][0]["operations"][0]["geometry"] = json!({ "select": sel });
        assert!(parse(&v).is_ok());
    }
    // SVG drawings work the same way.
    let mut v = planar(json!({ "profile": {} }));
    v["parts"][0]["source"]["format"] = json!("svg");
    assert!(parse(&v).is_ok());
}

#[test]
fn planar_operations_are_validated() {
    let op = "/setups/0/operations/0";
    assert_eq!(
        planar_errors(
            json!({ "profile": { "tabs": { "count": 0, "width": 0, "height": -1 } } }),
            |_| {}
        ),
        vec![
            ("invalid_value", format!("{op}/kind/profile/tabs/count")),
            ("invalid_value", format!("{op}/kind/profile/tabs/width")),
            ("invalid_value", format!("{op}/kind/profile/tabs/height")),
        ]
    );
    assert_eq!(
        planar_errors(json!({ "pocket": { "stepover": 0 } }), |_| {}),
        one("invalid_value", &format!("{op}/kind/pocket/stepover"))
    );
    assert_eq!(
        planar_errors(
            json!({ "drill": { "cycle": { "dwell": { "seconds": 0 } } } }),
            |_| {}
        ),
        one(
            "invalid_value",
            &format!("{op}/kind/drill/cycle/dwell/seconds")
        )
    );
    assert_eq!(
        planar_errors(json!({ "drill": { "diameters": [6, 3] } }), |_| {}),
        one("invalid_value", &format!("{op}/kind/drill/diameters"))
    );
    // A 2D drawing has no depth: bottom is required.
    assert_eq!(
        planar_errors(json!({ "drill": {} }), |v| v["setups"][0]["operations"]
            [0]["heights"] = json!({})),
        one("invalid_value", &format!("{op}/heights/bottom"))
    );
    // Profile, pocket and drill need a 2D drawing, and select curves or regions.
    assert_eq!(
        planar_errors(
            json!({ "pocket": {} }),
            |v| v["parts"][0]["source"]["format"] = json!("stl")
        ),
        one("unsupported", &format!("{op}/geometry/part"))
    );
    assert_eq!(
        planar_errors(json!({ "pocket": {} }), |v| v["setups"][0]["operations"]
            [0]["geometry"] =
            json!({ "select": { "edges": [1] } })),
        one("unsupported", &format!("{op}/geometry/select"))
    );
    // With several parts the operation must name one.
    assert_eq!(
        planar_errors(json!({ "pocket": {} }), |v| {
            let mut p = v["parts"][0].clone();
            p["id"] = json!("other");
            v["parts"].as_array_mut().unwrap().push(p);
        }),
        one("invalid_value", &format!("{op}/geometry/part"))
    );
    // Facing keeps working on any part and selects the whole stock only.
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["geometry"] =
            json!({ "select": { "curves": [0] } })),
        one("unsupported", &format!("{op}/geometry/select"))
    );
    assert!(errors(|v| v["parts"][0]["source"]["format"] = json!("dxf")).is_empty());
}

/// D30: `verify_part` names an STL part of the job.
#[test]
fn verify_part_names_a_3d_part() {
    let k = json!({ "profile": {} });
    let stl = json!({
        "id": "finished",
        "source": { "path": "finished.stl", "sha256": "0".repeat(64), "format": "stl" }
    });
    assert!(
        planar_errors(k.clone(), |v| {
            v["parts"].as_array_mut().unwrap().push(stl.clone());
            v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "plate" });
            v["setups"][0]["verify_part"] = json!("finished");
        })
        .is_empty()
    );
    // A STEP model of the finished shape is a 3D part too (M3.5).
    let mut step = stl.clone();
    step["source"]["format"] = json!("step");
    assert!(
        planar_errors(k.clone(), |v| {
            v["parts"].as_array_mut().unwrap().push(step.clone());
            v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "plate" });
            v["setups"][0]["verify_part"] = json!("finished");
        })
        .is_empty()
    );
    assert_eq!(
        planar_errors(k.clone(), |v| v["setups"][0]["verify_part"] = json!("nope")),
        one("unknown_reference", "/setups/0/verify_part")
    );
    assert_eq!(
        planar_errors(k, |v| v["setups"][0]["verify_part"] = json!("plate")),
        one("unsupported", "/setups/0/verify_part")
    );
}

#[test]
fn errors_are_reported_together() {
    let e = errors(|v| {
        v["setups"][0]["operations"][0]["feeds"]["cut"] = json!(0);
        v["setups"][0]["operations"][0]["tool_axis"] = json!({ "indexed": { "joints": {} } });
    });
    assert_eq!(e.len(), 2, "{e:?}");
}

#[test]
fn parse_errors_have_lines_and_schema_errors_pointers() {
    let mut v = base();
    v["setups"][0]["operations"][0]["kind"] = json!({ "adaptive": {} });
    let text = serde_json::to_string_pretty(&v).unwrap();
    let e = Job::from_json(&text, &library()).unwrap_err();
    assert_eq!(e[0].code, "parse");
    assert!(matches!(e[0].location, Location::Line { .. }), "{e:?}");
    assert_eq!(errors(|v| v["extra"] = json!(1))[0].0, "parse");
    assert_eq!(
        errors(|v| v["schema"] = json!("pathcraft.job/2")),
        one("schema_version", "/schema")
    );
}

/// Never crash (AGENTS.md rule 3): every truncation of a valid job is an error, not a panic.
#[test]
fn truncated_and_mangled_jobs_never_panic() {
    let text = serde_json::to_string_pretty(&base()).unwrap();
    for cut in 0..text.len() {
        if let Some(t) = text.get(..cut) {
            let _ = Job::from_json(t, &library());
        }
    }
    for (i, _) in text.char_indices().step_by(7) {
        let mangled = format!(
            "{}{}",
            text.get(..i).unwrap(),
            text.get(i + 1..).unwrap_or("")
        );
        let _ = Job::from_json(&mangled, &library());
    }
}
