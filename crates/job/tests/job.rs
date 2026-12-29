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
    // Wrapped and simultaneous axes validate in full since M7.5 (crates/job/tests/turning.rs):
    // on this table setup a facing is neither wrapped nor turned, said once.
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "wrapped": { "joint": "A" } })),
        one(
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/wrapped"
        )
    );
    let simultaneous = "/setups/0/operations/0/tool_axis/simultaneous".to_owned();
    assert_eq!(
        errors(|v| v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "simultaneous": { "policy": "x" } })),
        vec![
            ("invalid_value", format!("{simultaneous}/policy")),
            ("unsupported_axis_mode", simultaneous)
        ]
    );
}

/// Rotary setups validate in full since M6.3 (crates/job/tests/rotary.rs; planning them
/// answers `unsupported_axis_mode`): on this 3-axis machine rotary workholding names an axis it
/// lacks and keeps the plane, and a table setup has no cylinder clearance.
#[test]
fn multi_axis_readiness_rotary_workholding() {
    assert_eq!(
        errors(|v| v["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } })),
        vec![
            ("invalid_value", "/setups/0/clearance/plane".to_owned()),
            (
                "unknown_reference",
                "/setups/0/workholding/rotary/joint".to_owned()
            ),
        ]
    );
    assert_eq!(
        errors(|v| v["setups"][0]["clearance"] =
            json!({ "cylinder": { "clearance_r": 30, "safe_r": 35 } })),
        one("invalid_value", "/setups/0/clearance/cylinder")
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

/// Two tools of a job with one T number: the second is a `duplicate_id` at its number
/// (M2d.7: T numbers are unique in a job, not in a tool library).
#[test]
fn job_tools_have_unique_t_numbers() {
    let both = errors(|v| {
        let mut t = v["tools"][0].clone();
        t["id"] = json!("other");
        v["tools"].as_array_mut().unwrap().push(t);
    });
    assert_eq!(both, one("duplicate_id", "/tools/1/tool/number"));
    let fixed = errors(|v| {
        let mut t = v["tools"][0].clone();
        t["id"] = json!("other");
        t["tool"]["number"] = json!(2);
        v["tools"].as_array_mut().unwrap().push(t);
    });
    assert!(fixed.is_empty(), "{fixed:?}");
    // A job's tool needs its number: the job format is unchanged.
    let missing = errors(|v| {
        v["tools"][0]["tool"]
            .as_object_mut()
            .unwrap()
            .remove("number");
    });
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].0, "parse");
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
            clears: None,
            stepover: 0.4,
            pattern: PocketPattern::Offset,
            angle: 0.0,
            direction: CutDirection::Climb,
            feed_modulation: false,
            rest: false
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
    // Tabs are rectangular unless they say otherwise (D149); `triangle` reads back.
    let OpKind::Profile(p) = op(&full) else {
        panic!()
    };
    assert_eq!(p.tabs.map(|t| t.shape), Some(TabShape::Rect));
    // The default is not written: a job from before D149 writes back as it was (D27).
    let tabs_of = |job: &Job| {
        let v: serde_json::Value = serde_json::from_str(&job.to_json()).unwrap();
        v["setups"][0]["operations"][0]["kind"]["profile"]["tabs"].clone()
    };
    assert_eq!(
        tabs_of(&parse(&full).unwrap()),
        json!({ "count": 4, "width": 5.0, "height": 1.5 })
    );
    let tri = planar(json!({ "profile": {
        "tabs": { "count": 2, "width": 8, "height": 2, "shape": "triangle" }
    }}));
    let OpKind::Profile(p) = op(&tri) else {
        panic!()
    };
    assert_eq!(p.tabs.map(|t| t.shape), Some(TabShape::Triangle));
    let job = parse(&tri).unwrap();
    assert_eq!(tabs_of(&job)["shape"], json!("triangle"));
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
    // Feed modulation is on or off: any other value, or a misspelt name, is rejected.
    assert!(planar_errors(json!({ "pocket": { "feed_modulation": true } }), |_| {}).is_empty());
    for bad in [
        json!({ "feed_modulation": "yes" }),
        json!({ "feed_modulation": 1 }),
        json!({ "feed_modulation": null }),
        json!({ "feed_modulate": true }),
    ] {
        let e = planar_errors(json!({ "pocket": bad }), |_| {});
        assert_eq!(e.len(), 1, "{bad}: {e:?}");
        assert_eq!(e[0].0, "parse", "{bad}: {e:?}");
    }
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

/// M4.11: the `adaptive` kind parses with its defaults (the radii from the tool, so absent),
/// round trips, and reads a drawing like the other 2D kinds.
#[test]
fn adaptive_parses_with_its_defaults_and_round_trips() {
    let op = |v: &Value| parse(v).unwrap().setups[0].operations[0].kind.clone();
    let OpKind::Adaptive(a) = op(&planar(json!({ "adaptive": {} }))) else {
        panic!()
    };
    assert_eq!(a, Adaptive::default());
    assert_eq!(
        (a.target_engagement_deg, a.stepover, a.feed_modulation),
        (90.0, 0.2, true)
    );
    assert_eq!(
        (a.smoothing_radius, a.corner_radius, a.loop_radius),
        (None, None, None)
    );
    // The radii the format names for a 6 mm tool, and for a 2 mm one (the corner radius at
    // least 0.2 mm).
    assert_eq!(a.radii(6.0), (3.0, 0.30000000000000004, 3.0));
    assert_eq!(a.radii(2.0), (1.0, 0.2, 1.0));
    let full = planar(json!({ "adaptive": {
        "target_engagement_deg": 60, "stepover": 0.1, "smoothing_radius": 2,
        "corner_radius": 0.5, "loop_radius": 1, "direction": "conventional",
        "feed_modulation": false
    }}));
    let job = parse(&full).unwrap();
    let OpKind::Adaptive(b) = &job.setups[0].operations[0].kind else {
        panic!()
    };
    assert_eq!(
        b,
        &Adaptive {
            target_engagement_deg: 60.0,
            stepover: 0.1,
            smoothing_radius: Some(2.0),
            corner_radius: Some(0.5),
            loop_radius: Some(1.0),
            direction: CutDirection::Conventional,
            feed_modulation: false,
        }
    );
    assert_eq!(b.radii(6.0), (2.0, 0.5, 1.0));
    let text = job.to_json();
    assert_eq!(parse(&serde_json::from_str(&text).unwrap()).unwrap(), job);
    // The defaults are written out as such; the radii only when given.
    let written: Value =
        serde_json::from_str(&parse(&planar(json!({ "adaptive": {} }))).unwrap().to_json())
            .unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"],
        json!({ "adaptive": { "target_engagement_deg": 90.0, "stepover": 0.2,
                              "direction": "climb", "feed_modulation": true } })
    );
    assert_eq!(job.setups[0].operations[0].kind.name(), "adaptive");
    assert_eq!(job.setups[0].operations[0].kind.head(), Head::Spindle);
    assert!(!job.setups[0].operations[0].kind.needs_solid());
    // A misspelt field is a parse error, never ignored.
    let e = planar_errors(json!({ "adaptive": { "target_engagement": 90 } }), |_| {});
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].0, "parse");
}

/// M5.7: the `vcarve` kind parses and round-trips; it reads a drawing with a V-bit, needs no
/// bottom (its depth comes from the bit and the region), and refuses the shared fields it
/// would drop: a ramp or helix entry, leads and allowances.
#[test]
fn vcarve_parses_and_is_validated_at_its_fields() {
    let op = "/setups/0/operations/0";
    let carve = |edit: &dyn Fn(&mut Value)| {
        let mut v = planar(json!({ "vcarve": {} }));
        v["tools"][0]["tool"]["cutter"] =
            json!({ "kind": "vbit", "d": 6.35, "angle": 60, "tip_d": 0 });
        v["setups"][0]["operations"][0]["heights"] = json!({});
        edit(&mut v);
        v
    };
    let codes = |v: &Value| -> Vec<(&'static str, String)> {
        match parse(v) {
            Ok(_) => vec![],
            Err(es) => es
                .into_iter()
                .map(|e| (e.code, e.location.to_string()))
                .collect(),
        }
    };
    let job = parse(&carve(&|_| {})).unwrap();
    let o = &job.setups[0].operations[0];
    assert_eq!(o.kind, OpKind::Vcarve(Vcarve::default()));
    assert_eq!(o.kind.name(), "vcarve");
    assert!(!o.kind.needs_solid());
    assert_eq!(o.kind.head(), Head::Spindle);
    assert_eq!(o.heights.bottom, None);
    let written: Value = serde_json::from_str(&job.to_json()).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"],
        json!({ "vcarve": {} })
    );
    assert_eq!(parse(&written).unwrap(), job);
    // A bottom (the maximum depth) and a step-down (passes) are its own to give.
    assert_eq!(
        codes(&carve(&|v| v["setups"][0]["operations"][0]["heights"] =
            json!({ "top": 20, "bottom": 18, "step_down": 0.5 }))),
        vec![]
    );
    // Flat-bottom mode (M5.8) is an option of the kind; its floor is `heights.bottom`, which
    // it then needs. Written only when set.
    let flat = carve(&|v| {
        v["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "flat_bottom": true } });
        v["setups"][0]["operations"][0]["heights"] = json!({ "bottom": 18 });
    });
    let job_flat = parse(&flat).unwrap();
    assert_eq!(
        job_flat.setups[0].operations[0].kind,
        OpKind::Vcarve(Vcarve {
            flat_bottom: true,
            ..Vcarve::default()
        })
    );
    let written: Value = serde_json::from_str(&job_flat.to_json()).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"],
        json!({ "vcarve": { "flat_bottom": true } })
    );
    assert_eq!(
        codes(&carve(&|v| v["setups"][0]["operations"][0]["kind"] =
            json!({ "vcarve": { "flat_bottom": true } }))),
        one("invalid_value", &format!("{op}/heights/bottom"))
    );
    // The start depth (M5.38): written only when set, never negative.
    let started = parse(&carve(&|v| {
        v["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "start_depth": 1.25 } })
    }))
    .unwrap();
    assert_eq!(
        started.setups[0].operations[0].kind,
        OpKind::Vcarve(Vcarve {
            start_depth: 1.25,
            ..Vcarve::default()
        })
    );
    let written: Value = serde_json::from_str(&started.to_json()).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"],
        json!({ "vcarve": { "start_depth": 1.25 } })
    );
    let zero = parse(&carve(&|v| {
        v["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "start_depth": 0 } })
    }))
    .unwrap();
    assert_eq!(zero, job);
    assert_eq!(
        codes(&carve(&|v| v["setups"][0]["operations"][0]["kind"] =
            json!({ "vcarve": { "start_depth": -0.5 } }))),
        one("invalid_value", &format!("{op}/kind/vcarve/start_depth"))
    );
    // A misspelt or foreign parameter is a parse error, never dropped.
    let e = codes(&carve(&|v| {
        v["setups"][0]["operations"][0]["kind"] = json!({ "vcarve": { "max_depth": 2 } })
    }));
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].0, "parse");
    // Only a V-bit carves.
    assert_eq!(
        codes(&carve(
            &|v| v["tools"][0]["tool"]["cutter"] = json!({ "kind": "flat", "d": 6 })
        )),
        one("unsupported", &format!("{op}/tool"))
    );
    // A drawing, as the other 2D kinds.
    assert_eq!(
        codes(&carve(&|v| v["parts"][0]["source"]["format"] = json!("stl"))),
        one("unsupported", &format!("{op}/geometry/part"))
    );
    assert_eq!(
        codes(&carve(&|v| v["setups"][0]["operations"][0]["geometry"] =
            json!({ "select": { "faces": [0] } }))),
        one("unsupported", &format!("{op}/geometry/select"))
    );
    for (linking, field) in [
        (json!({ "entry": { "ramp": { "angle": 3 } } }), "entry"),
        (
            json!({ "entry": { "helix": { "r": 2, "angle": 3 } } }),
            "entry",
        ),
        (json!({ "lead_in": { "arc": { "r": 2 } } }), "lead_in"),
        (
            json!({ "lead_out": { "line": { "length": 2 } } }),
            "lead_out",
        ),
    ] {
        assert_eq!(
            codes(&carve(
                &|v| v["setups"][0]["operations"][0]["linking"] = linking.clone()
            )),
            one("unsupported", &format!("{op}/linking/{field}")),
            "{linking}"
        );
    }
    for name in ["allowance_xy", "allowance_z"] {
        assert_eq!(
            codes(&carve(
                &|v| v["setups"][0]["operations"][0]["heights"][name] = json!(0.1)
            )),
            one("unsupported", &format!("{op}/heights/{name}"))
        );
        // Zero leaves nothing, and is still a field V-carving does not read (D165).
        assert_eq!(
            codes(&carve(
                &|v| v["setups"][0]["operations"][0]["heights"][name] = json!(0)
            )),
            one("ignored_field", &format!("{op}/heights/{name}"))
        );
    }
}

/// M4.11: adaptive's parameters are checked at their pointers, its radii against the tool's;
/// it needs a drawing and a bottom like the other 2D kinds; an entry or a lead it would not
/// use is `unsupported` (golden rule 2).
#[test]
fn adaptive_is_validated_at_its_fields() {
    let op = "/setups/0/operations/0";
    let k = |f: &str| format!("{op}/kind/adaptive/{f}");
    for (params, field) in [
        (
            json!({ "target_engagement_deg": 5 }),
            "target_engagement_deg",
        ),
        (
            json!({ "target_engagement_deg": 181 }),
            "target_engagement_deg",
        ),
        (json!({ "stepover": 0 }), "stepover"),
        (json!({ "stepover": 0.6 }), "stepover"),
        // 0.3 engages 66.4°, less than 2° below a target of 68°.
        (
            json!({ "stepover": 0.3, "target_engagement_deg": 68 }),
            "stepover",
        ),
        (json!({ "smoothing_radius": -1 }), "smoothing_radius"),
        (json!({ "corner_radius": 0.1 }), "corner_radius"),
        // More than the 6 mm tool's radius.
        (json!({ "corner_radius": 3.5 }), "corner_radius"),
        (json!({ "loop_radius": 0 }), "loop_radius"),
        (json!({ "loop_radius": 4 }), "loop_radius"),
    ] {
        assert_eq!(
            planar_errors(json!({ "adaptive": params.clone() }), |_| {}),
            one("invalid_value", &k(field)),
            "{params}"
        );
    }
    let e = parse(&planar(
        json!({ "adaptive": { "stepover": 0.3, "target_engagement_deg": 68 } }),
    ))
    .unwrap_err();
    assert!(
        e[0].message.contains("engages 66.4°")
            && e[0].message.contains("use a stepover of at most 0.296"),
        "{}",
        e[0].message
    );
    // Within the ranges: a target of 180 (slotting allowed), the largest stepover, radii up
    // to the tool radius.
    for ok in [
        json!({ "target_engagement_deg": 180, "stepover": 0.5 }),
        json!({ "target_engagement_deg": 10, "stepover": 0.001 }),
        json!({ "smoothing_radius": 0, "corner_radius": 3, "loop_radius": 0.2 }),
    ] {
        assert!(
            planar_errors(json!({ "adaptive": ok.clone() }), |_| {}).is_empty(),
            "{ok}"
        );
    }
    // A drawing and a bottom, as for the other 2D kinds.
    assert_eq!(
        planar_errors(
            json!({ "adaptive": {} }),
            |v| v["parts"][0]["source"]["format"] = json!("stl")
        ),
        one("unsupported", &format!("{op}/geometry/part"))
    );
    assert_eq!(
        planar_errors(json!({ "adaptive": {} }), |v| v["setups"][0]["operations"]
            [0]["heights"] =
            json!({})),
        one("invalid_value", &format!("{op}/heights/bottom"))
    );
    // Its entries are its own: a ramp, a helix or a lead is refused, a plunge is fine.
    for (linking, field) in [
        (json!({ "entry": { "ramp": { "angle": 3 } } }), "entry"),
        (
            json!({ "entry": { "helix": { "r": 2, "angle": 3 } } }),
            "entry",
        ),
        (json!({ "lead_in": { "arc": { "r": 2 } } }), "lead_in"),
        (
            json!({ "lead_out": { "line": { "length": 2 } } }),
            "lead_out",
        ),
    ] {
        assert_eq!(
            planar_errors(json!({ "adaptive": {} }), |v| v["setups"][0]["operations"]
                [0]["linking"] =
                linking.clone()),
            one("unsupported", &format!("{op}/linking/{field}")),
            "{linking}"
        );
    }
    assert!(
        planar_errors(json!({ "adaptive": {} }), |v| v["setups"][0]["operations"]
            [0]["linking"] =
            json!({ "entry": "plunge" }))
        .is_empty()
    );
    // A non-finite number never passes (JSON has none, but a value built in code may).
    let mut job = parse(&planar(json!({ "adaptive": {} }))).unwrap();
    if let OpKind::Adaptive(a) = &mut job.setups[0].operations[0].kind {
        a.target_engagement_deg = f64::NAN;
        a.stepover = f64::INFINITY;
        a.corner_radius = Some(f64::NAN);
    }
    let codes: Vec<String> = job
        .validate(&library())
        .into_iter()
        .map(|e| e.location.to_string())
        .collect();
    assert_eq!(
        codes,
        [
            k("target_engagement_deg"),
            k("stepover"),
            k("corner_radius")
        ]
    );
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
    v["setups"][0]["operations"][0]["kind"] = json!({ "trochoidal": {} });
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

/// The base job with its operation's kind set to `kind` (on the STL part; heights none).
fn solid(kind: Value) -> Value {
    let mut v = base();
    v["setups"][0]["operations"][0]["kind"] = kind;
    v["setups"][0]["operations"][0]["heights"] = json!({});
    v
}

fn solid_errors(kind: Value, edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = solid(kind);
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
fn the_3d_operations_parse_with_their_defaults_and_round_trip() {
    let op = |v: &Value| parse(v).unwrap().setups[0].operations[0].kind.clone();
    assert_eq!(
        op(&solid(json!({ "dropcutter": { "stepover": 1 } }))),
        OpKind::Dropcutter(Dropcutter {
            stepover: 1.0,
            angle: 0.0,
            pattern: FacingPattern::Zigzag,
            slope: None,
            rest: false,
        })
    );
    assert_eq!(
        op(&solid(json!({ "waterline": {} }))),
        OpKind::Waterline(Waterline {
            direction: CutDirection::Climb,
            flat_levels: true,
            slope: None,
            order: WaterlineOrder::Level,
            stepover: None,
        })
    );
    // The stepover along the surface (M2m.9): read, written back, and left out when unset.
    let along = solid(json!({ "waterline": { "stepover": 0.5 } }));
    assert!(matches!(
        op(&along),
        OpKind::Waterline(Waterline {
            stepover: Some(s),
            ..
        }) if s == 0.5
    ));
    let written = serde_json::to_value(Waterline {
        stepover: Some(0.5),
        ..Waterline::default()
    })
    .unwrap();
    assert_eq!(written["stepover"], json!(0.5));
    // The order by region (M2h.14): read, and written back; the default is left out.
    let region = solid(json!({ "waterline": { "order": "region" } }));
    assert!(matches!(
        op(&region),
        OpKind::Waterline(Waterline {
            order: WaterlineOrder::Region,
            ..
        })
    ));
    let default = serde_json::to_value(Waterline::default()).unwrap();
    assert!(default.get("order").is_none(), "{default}");
    assert!(default.get("stepover").is_none(), "{default}");
    let written = serde_json::to_value(Waterline {
        order: WaterlineOrder::Region,
        ..Waterline::default()
    })
    .unwrap();
    assert_eq!(written["order"], json!("region"));
    assert_eq!(
        op(&solid(json!({ "zlevel": {} }))),
        OpKind::Zlevel(Zlevel {
            stepover: 0.4,
            pattern: PocketPattern::Offset,
            angle: 0.0,
            direction: CutDirection::Climb,
            rest: false,
            adaptive: None,
        })
    );
    // Every field set, in STEP and 3MF parts too, written back to the same job.
    for (kind, format) in [
        (
            json!({ "dropcutter": { "stepover": 0.8, "angle": 30, "pattern": "one_way",
                                    "slope": { "max_deg": 45 }, "rest": true } }),
            "stl",
        ),
        (
            json!({ "waterline": { "direction": "conventional", "flat_levels": false,
                                   "slope": { "min_deg": 45, "max_deg": 90 } } }),
            "step",
        ),
        (
            json!({ "zlevel": { "stepover": 0.5, "pattern": "zigzag", "angle": 90,
                                "direction": "conventional", "rest": true } }),
            "3mf",
        ),
    ] {
        let mut v = solid(kind.clone());
        v["parts"][0]["source"]["format"] = json!(format);
        let job = parse(&v).unwrap();
        let text = job.to_json();
        assert_eq!(parse(&serde_json::from_str(&text).unwrap()).unwrap(), job);
        // Every value as given, none left at its default.
        let given: OpKind = serde_json::from_value(kind.clone()).unwrap();
        assert_eq!(job.setups[0].operations[0].kind, given);
        let defaults: OpKind = serde_json::from_value(match given.name() {
            "dropcutter" => json!({ "dropcutter": { "stepover": 0.8 } }),
            n => json!({ n: {} }),
        })
        .unwrap();
        assert_ne!(given, defaults, "{kind}");
    }
    let slope = Slope {
        min_deg: Some(45.0),
        max_deg: None,
    };
    assert_eq!(slope.range(), (45.0, 90.0));
    assert_eq!(Slope::default().range(), (0.0, 90.0));
}

#[test]
fn the_3d_operations_are_validated_at_their_fields() {
    let op = "/setups/0/operations/0";
    let kind = |k: &str| format!("{op}/kind/{k}");
    // The raster's stepover is in mm, above 0 and at most the tool's diameter (6 mm).
    for bad in [0.0, -1.0, 6.5] {
        assert_eq!(
            solid_errors(json!({ "dropcutter": { "stepover": bad } }), |_| {}),
            one("invalid_value", &format!("{}/stepover", kind("dropcutter"))),
            "{bad}"
        );
    }
    assert!(solid_errors(json!({ "dropcutter": { "stepover": 6 } }), |_| {}).is_empty());
    // So is a waterline's stepover along the surface (M2m.9), when it is given.
    for bad in [0.0, -1.0, 6.5] {
        assert_eq!(
            solid_errors(json!({ "waterline": { "stepover": bad } }), |_| {}),
            one("invalid_value", &format!("{}/stepover", kind("waterline"))),
            "{bad}"
        );
    }
    assert!(solid_errors(json!({ "waterline": { "stepover": 6 } }), |_| {}).is_empty());
    assert!(solid_errors(json!({ "waterline": {} }), |_| {}).is_empty());
    // A stepover is required: a raster has no default spacing.
    assert_eq!(
        solid_errors(json!({ "dropcutter": {} }), |_| {})[0].0,
        "parse"
    );
    // `top` and `step_down` do not apply to a raster.
    assert_eq!(
        solid_errors(json!({ "dropcutter": { "stepover": 1 } }), |v| v["setups"]
            [0]["operations"][0]["heights"] =
            json!({ "top": 0, "step_down": 1 })),
        vec![
            ("invalid_value", format!("{op}/heights/top")),
            ("invalid_value", format!("{op}/heights/step_down")),
        ]
    );
    // Slopes: from 0 to 90 degrees, the least not above the greatest, at least one given.
    assert_eq!(
        solid_errors(
            json!({ "waterline": { "slope": { "min_deg": -1, "max_deg": 91 } } }),
            |_| {}
        ),
        vec![
            (
                "invalid_value",
                format!("{}/slope/min_deg", kind("waterline"))
            ),
            (
                "invalid_value",
                format!("{}/slope/max_deg", kind("waterline"))
            ),
        ]
    );
    assert_eq!(
        solid_errors(
            json!({ "dropcutter": { "stepover": 1, "slope": { "min_deg": 50, "max_deg": 40 } } }),
            |_| {}
        ),
        one(
            "invalid_value",
            &format!("{}/slope/max_deg", kind("dropcutter"))
        )
    );
    assert_eq!(
        solid_errors(json!({ "waterline": { "slope": {} } }), |_| {}),
        one("invalid_value", &format!("{}/slope", kind("waterline")))
    );
    // The Z-level stepover is a fraction of the diameter, at most 0.5.
    for bad in [0.0, 0.6] {
        assert_eq!(
            solid_errors(json!({ "zlevel": { "stepover": bad } }), |_| {}),
            one("invalid_value", &format!("{}/stepover", kind("zlevel"))),
            "{bad}"
        );
    }
    // A 3D operation machines a 3D part, the whole of it or (waterline, raster) its faces.
    for k in [
        json!({ "dropcutter": { "stepover": 1 } }),
        json!({ "waterline": {} }),
        json!({ "zlevel": {} }),
    ] {
        assert_eq!(
            solid_errors(k.clone(), |v| v["parts"][0]["source"]["format"] =
                json!("dxf")),
            one("unsupported", &format!("{op}/geometry/part")),
            "{k}"
        );
        // A face selection: only the waterline and the raster take one (`tests/faces.rs`).
        if k.get("zlevel").is_some() {
            assert_eq!(
                solid_errors(k.clone(), |v| v["setups"][0]["operations"][0]["geometry"] =
                    json!({ "select": { "faces": [1] } })),
                one("unsupported", &format!("{op}/geometry/select")),
                "{k}"
            );
        }
        assert_eq!(
            solid_errors(k.clone(), |v| v["setups"][0]["operations"][0]["geometry"] =
                json!({ "select": { "edges": [1] } })),
            one("unsupported", &format!("{op}/geometry/select")),
            "{k}"
        );
        // With several parts it names one.
        assert_eq!(
            solid_errors(k.clone(), |v| {
                let mut p = v["parts"][0].clone();
                p["id"] = json!("other");
                v["parts"].as_array_mut().unwrap().push(p);
            }),
            one("invalid_value", &format!("{op}/geometry/part")),
            "{k}"
        );
    }
}

/// M4.7: Z-level roughing takes adaptive clearing's parameters as `adaptive`: parsed with the
/// `adaptive` kind's defaults, written back, absent when not given, and validated at its own
/// fields. What the adaptive passes would drop is `unsupported` at the member (golden rule 2):
/// the offset passes' parameters changed from their defaults, `rest`, a ramp or helix entry,
/// and a tool that is not a flat end mill.
#[test]
fn zlevel_takes_adaptive_passes_and_refuses_what_they_would_drop() {
    let op = "/setups/0/operations/0";
    let z = |f: &str| format!("{op}/kind/zlevel/{f}");
    let job = parse(&solid(json!({ "zlevel": { "adaptive": {} } }))).unwrap();
    let OpKind::Zlevel(kind) = &job.setups[0].operations[0].kind else {
        panic!("not zlevel");
    };
    assert_eq!(kind.adaptive, Some(Adaptive::default()));
    let text = job.to_json();
    assert_eq!(parse(&serde_json::from_str(&text).unwrap()).unwrap(), job);
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        written["setups"][0]["operations"][0]["kind"]["zlevel"]["adaptive"],
        json!({ "target_engagement_deg": 90.0, "stepover": 0.2, "direction": "climb",
                "feed_modulation": true })
    );
    // Without it the member is not written: files from before it read and write as they did.
    let plain: Value =
        serde_json::from_str(&parse(&solid(json!({ "zlevel": {} }))).unwrap().to_json()).unwrap();
    assert!(
        plain["setups"][0]["operations"][0]["kind"]["zlevel"]
            .get("adaptive")
            .is_none()
    );
    // An unknown member of it is a parse error, as in the `adaptive` kind.
    assert_eq!(
        solid_errors(
            json!({ "zlevel": { "adaptive": { "target": 90 } } }),
            |_| {}
        )[0]
        .0,
        "parse"
    );
    // Its own fields, at their pointers under `zlevel/adaptive`.
    for (params, field) in [
        (
            json!({ "target_engagement_deg": 5 }),
            "target_engagement_deg",
        ),
        (json!({ "stepover": 0.6 }), "stepover"),
        (
            json!({ "stepover": 0.3, "target_engagement_deg": 68 }),
            "stepover",
        ),
        (json!({ "smoothing_radius": -1 }), "smoothing_radius"),
        (json!({ "corner_radius": 3.5 }), "corner_radius"),
        (json!({ "loop_radius": 0 }), "loop_radius"),
    ] {
        assert_eq!(
            solid_errors(json!({ "zlevel": { "adaptive": params.clone() } }), |_| {}),
            one("invalid_value", &z(&format!("adaptive/{field}"))),
            "{params}"
        );
    }
    assert!(
        solid_errors(
            json!({ "zlevel": { "adaptive": { "target_engagement_deg": 120, "stepover": 0.4,
                    "direction": "conventional", "feed_modulation": false,
                    "corner_radius": 0.5 } } }),
            |_| {}
        )
        .is_empty()
    );
    // The offset and zigzag passes' parameters, and rest machining.
    for (member, value) in [
        ("stepover", json!(0.3)),
        ("pattern", json!("zigzag")),
        ("angle", json!(45)),
        ("direction", json!("conventional")),
        ("rest", json!(true)),
    ] {
        let mut kind = json!({ "zlevel": { "adaptive": {} } });
        kind["zlevel"][member] = value;
        // `rest` needs an operation before it; that error is not this one's concern.
        let errors = solid_errors(kind, |_| {});
        assert!(
            errors.contains(&("unsupported", z(member))),
            "{member}: {errors:?}"
        );
    }
    // Their defaults written out are fine.
    assert!(
        solid_errors(
            json!({ "zlevel": { "adaptive": {}, "stepover": 0.4, "pattern": "offset",
                    "angle": 0, "direction": "climb", "rest": false } }),
            |_| {}
        )
        .is_empty()
    );
    // The entries are the adaptive passes' own.
    for entry in [
        json!({ "ramp": { "angle": 3 } }),
        json!({ "helix": { "r": 2, "angle": 3 } }),
    ] {
        assert_eq!(
            solid_errors(json!({ "zlevel": { "adaptive": {} } }), |v| v["setups"]
                [0]["operations"][0]["linking"] =
                json!({ "entry": entry.clone() })),
            one("unsupported", &format!("{op}/linking/entry")),
            "{entry}"
        );
        // Without adaptive passes the same entry is a level's usual one.
        assert!(
            solid_errors(json!({ "zlevel": {} }), |v| v["setups"][0]["operations"]
                [0]["linking"] =
                json!({ "entry": entry.clone() }))
            .is_empty()
        );
    }
    // A flat end mill only; offset passes take a ball too.
    let ball = |v: &mut Value| v["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 6 });
    assert_eq!(
        solid_errors(json!({ "zlevel": { "adaptive": {} } }), ball),
        one("unsupported", &format!("{op}/tool"))
    );
    assert!(solid_errors(json!({ "zlevel": {} }), ball).is_empty());
}

/// M5.5: the `chamfer` kind parses with its defaults, round trips, reads a drawing like the
/// other 2D kinds, needs no `heights.bottom`, and takes a chamfer mill or a V-bit only.
#[test]
fn chamfer_parses_with_its_defaults_and_is_validated() {
    let with_tool = |kind: Value, cutter: Value| {
        let mut v = planar(kind);
        v["tools"][0]["tool"]["cutter"] = cutter;
        v["setups"][0]["operations"][0]["heights"] = json!({});
        v
    };
    let mill = json!({ "kind": "chamfer", "d": 12, "angle": 90, "tip_d": 2 });
    let v = with_tool(json!({ "chamfer": { "width": 1.5 } }), mill.clone());
    let job = parse(&v).unwrap();
    assert_eq!(
        job.setups[0].operations[0].kind,
        OpKind::Chamfer(Chamfer {
            width: 1.5,
            tip_offset: 0.5,
            side: ChamferSide::Outside,
            direction: CutDirection::Climb,
        })
    );
    assert_eq!(job.setups[0].operations[0].kind.name(), "chamfer");
    assert_eq!(Job::from_json(&job.to_json(), &library()).unwrap(), job);
    let full = json!({ "chamfer": {
        "width": 2.5, "tip_offset": 0.25, "side": "inside", "direction": "conventional" } });
    let job = parse(&with_tool(full.clone(), mill.clone())).unwrap();
    let written: Value = serde_json::from_str(&job.to_json()).unwrap();
    assert_eq!(written["setups"][0]["operations"][0]["kind"], full);
    // A V-bit bevels too.
    let vbit = json!({ "kind": "vbit", "d": 6, "angle": 60, "tip_d": 0 });
    assert!(parse(&with_tool(json!({ "chamfer": { "width": 1 } }), vbit)).is_ok());

    let located = |v: &Value| -> Vec<(&'static str, String)> {
        parse(v)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect()
    };
    let op = "/setups/0/operations/0";
    // The width is required; unknown fields and sides are parse errors.
    for bad in [
        json!({}),
        json!({ "width": 1, "depth": 1 }),
        json!({ "width": 1, "side": "on" }),
    ] {
        let e = located(&with_tool(json!({ "chamfer": bad }), mill.clone()));
        assert_eq!(e.len(), 1, "{bad}: {e:?}");
        assert_eq!(e[0].0, "parse", "{bad}: {e:?}");
    }
    for (bad, field) in [
        (json!({ "width": 0 }), "width"),
        (json!({ "width": -1 }), "width"),
        (json!({ "width": 1, "tip_offset": -0.1 }), "tip_offset"),
    ] {
        assert_eq!(
            located(&with_tool(json!({ "chamfer": bad }), mill.clone())),
            one("invalid_value", &format!("{op}/kind/chamfer/{field}"))
        );
    }
    // An end mill and an engraver are refused at the operation's tool.
    for cutter in [
        json!({ "kind": "flat", "d": 6 }),
        json!({ "kind": "engraver", "d": 3, "angle": 30, "tip_flat": 0.2 }),
    ] {
        assert_eq!(
            located(&with_tool(json!({ "chamfer": { "width": 1 } }), cutter)),
            one("unsupported", &format!("{op}/tool"))
        );
    }
    // It leaves the cut straight up: a lead-in is fine, a lead-out refused.
    let mut leads = with_tool(json!({ "chamfer": { "width": 1 } }), mill.clone());
    leads["setups"][0]["operations"][0]["linking"] = json!({ "lead_in": { "arc": { "r": 2 } } });
    assert!(parse(&leads).is_ok());
    leads["setups"][0]["operations"][0]["linking"] = json!({ "lead_out": { "arc": { "r": 2 } } });
    assert_eq!(
        located(&leads),
        one("unsupported", &format!("{op}/linking/lead_out"))
    );
    // It reads a drawing's curves and regions.
    let mut solid = with_tool(json!({ "chamfer": { "width": 1 } }), mill.clone());
    solid["parts"][0]["source"]["format"] = json!("stl");
    assert_eq!(
        located(&solid),
        one("unsupported", &format!("{op}/geometry/part"))
    );
    let mut faces = with_tool(json!({ "chamfer": { "width": 1 } }), mill);
    faces["setups"][0]["operations"][0]["geometry"] = json!({ "select": { "faces": [0] } });
    assert_eq!(
        located(&faces),
        one("unsupported", &format!("{op}/geometry/select"))
    );
}

/// A page anchor (M2m.13): a drawing's, read and written back; a solid has no page.
#[test]
fn a_page_anchor_is_a_drawings() {
    let page = json!({ "page": { "x": "min", "y": "mid", "z": "min" } });
    let drawing = |v: &mut Value| {
        v["parts"][0]["source"]["format"] = json!("svg");
        v["parts"][0]["source"]["path"] = json!("marks.svg");
        v["parts"][0]["anchor"] = page.clone();
    };
    let mut v = base();
    drawing(&mut v);
    let job = parse(&v).unwrap();
    let want = Anchor::Page(BoxPoint {
        x: Along::Min,
        y: Along::Mid,
        z: Along::Min,
    });
    assert_eq!(job.parts[0].anchor, want);
    assert!(want.is_page() && !want.is_file_zero());
    assert_eq!(serde_json::to_value(want).unwrap(), page);
    // The point of a page is taken as of a box, from the page's corners.
    assert_eq!(
        want.point([0.0, 0.0, 0.0], [200.0, 28.0, 0.0]),
        [0.0, 14.0, 0.0]
    );
    // A solid: no page.
    assert_eq!(
        errors(|v| v["parts"][0]["anchor"] = page.clone()),
        one("invalid_value", "/parts/0/anchor")
    );
}
