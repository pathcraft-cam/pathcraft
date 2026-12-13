//! Rotary setups in the job format (M6.3; architecture §12.1, D44, D63, D64): a removable rotary
//! unit with its body on the machine, `rotary_mounted` on the setup, the optional radii of the
//! clearance cylinder with their defaults, every rule of a rotary setup an error at its pointer,
//! and the kinematic chain of a rotary setup.
//!
//! The test machine is the generic 3-axis router with a rotary axis A. By RS274's convention A
//! turns about the X axis, positive by the right-hand rule about +X: `dir` [1, 0, 0]. Its pivot
//! line runs through (0, 150, −40) in machine coordinates, through the machine's G54 origin
//! (150, 150, −40).

use pathcraft_job::rotary::CylinderRadii;
use pathcraft_job::rotary::StockSolid;
use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The 4-axis machine: the generic router with a removable A unit whose housing reaches up to
/// 20 mm above the axis, 40 mm to either side of it.
fn machine(edit: impl Fn(&mut Value)) -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600,
        "removable": true,
        "body": { "box": { "min": [-60, 110, -90], "max": [-10, 190, -20] } }
    }));
    m["kinematics"]["part_side"] = json!(["A"]);
    edit(&mut m);
    m
}

/// A job on `machine` (inline) with one rotary setup: a 100 × 30 × 30 block on the axis, the
/// WCS origin on it, the clearance cylinder's radii left to their defaults.
fn job(m: Value, edit: impl Fn(&mut Value)) -> Value {
    let mut v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": m },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "p.stl", "sha256": "0".repeat(64), "format": "stl" } }],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "box": { "min": [0, -15, -15], "max": [100, 15, 15] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "operations": [{ "id": "op", "tool": "t", "kind": { "facing": {} },
                             "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                             "heights": { "bottom": 10 } }]
        }]
    });
    edit(&mut v);
    v
}

fn parse(v: &Value) -> Result<Job, Vec<DataError>> {
    Job::from_json(&v.to_string(), &BTreeMap::new())
}

/// (code, pointer) of every error.
fn errors(v: &Value) -> Vec<(&'static str, String)> {
    match parse(v) {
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

fn inline(j: &Job) -> &Machine {
    match &j.machine {
        MachineSel::Inline(m) => m,
        MachineSel::Ref { .. } => panic!("inline machine expected"),
    }
}

fn radii(j: &Job) -> CylinderRadii {
    let stock = StockSolid::of(&j.setups[0].stock.shape).unwrap();
    j.cylinder_radii(0, inline(j), &stock).unwrap().unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_rotary_setup_validates_and_round_trips() {
    let j = parse(&job(machine(|_| {}), |_| {})).unwrap();
    let s = &j.setups[0];
    assert!(s.rotary_mounted);
    assert_eq!(
        s.clearance,
        Clearance::Cylinder {
            clearance_r: None,
            safe_r: None
        }
    );
    let Some(Axis::Rotary {
        removable, body, ..
    }) = inline(&j).axis("A")
    else {
        panic!("no rotary A")
    };
    assert!(*removable);
    assert_eq!(
        *body,
        Some(FixtureShape::Box {
            min: [-60.0, 110.0, -90.0],
            max: [-10.0, 190.0, -20.0]
        })
    );
    // Written back as read: the defaults stay unwritten (D27).
    let written: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(written["setups"][0].get("rotary_mounted"), None);
    assert_eq!(written["setups"][0]["clearance"], json!({ "cylinder": {} }));
    assert_eq!(parse(&written).unwrap(), j);
    // A machine without the new fields writes none of them.
    let plain = Machine::from_json(MACHINE).unwrap();
    assert!(!plain.to_json().contains("removable") && !plain.to_json().contains("body"));
    let unmounted = parse(&job(machine(|_| {}), |v| {
        v["setups"][0]["workholding"] = json!("table");
        v["setups"][0]["clearance"] = json!({ "plane": {} });
        v["setups"][0]["rotary_mounted"] = json!(false);
    }))
    .unwrap();
    let written: Value = serde_json::from_str(&unmounted.to_json()).unwrap();
    assert_eq!(written["setups"][0]["rotary_mounted"], json!(false));
}

/// D64: `safe_r` defaults to the farthest of the stock (the block's corner, √(15² + 15²) from
/// the axis), the workpiece-frame fixtures and the top of the unit's body (its top corners
/// 40 mm beside and 20 mm above the axis: √2000), plus 5 mm; `clearance_r` to `safe_r`.
#[test]
fn the_radii_default_to_the_farthest_material_plus_5_mm() {
    let j = parse(&job(machine(|_| {}), |_| {})).unwrap();
    let r = radii(&j);
    assert!(close(r.safe_r, 2000f64.sqrt() + 5.0), "{r:?}");
    assert!(close(r.clearance_r, r.safe_r), "{r:?}");
    // Without the body, the stock's corner.
    let j = parse(&job(
        machine(|m| {
            m["axes"][3].as_object_mut().unwrap().remove("body");
        }),
        |_| {},
    ))
    .unwrap();
    assert!(close(radii(&j).safe_r, 450f64.sqrt() + 5.0));
    // A chuck (a workpiece-frame fixture) farther out than the stock: its corner counts.
    let j = parse(&job(
        machine(|m| {
            m["axes"][3].as_object_mut().unwrap().remove("body");
        }),
        |v| {
            v["setups"][0]["fixtures"] = json!([{ "name": "chuck",
                "shape": { "box": { "min": [-20, -30, -30], "max": [0, 30, 30] } } }]);
        },
    ))
    .unwrap();
    assert!(close(radii(&j).safe_r, 1800f64.sqrt() + 5.0));
    // Given radii are kept.
    let j = parse(&job(machine(|_| {}), |v| {
        v["setups"][0]["clearance"] = json!({ "cylinder": { "clearance_r": 60, "safe_r": 50 } })
    }))
    .unwrap();
    assert_eq!(
        radii(&j),
        CylinderRadii {
            clearance_r: 60.0,
            safe_r: 50.0
        }
    );
    // Cylinder stock about the axis: its radius.
    let j = parse(&job(
        machine(|m| {
            m["axes"][3].as_object_mut().unwrap().remove("body");
        }),
        |v| {
            v["setups"][0]["stock"]["shape"] = json!({ "cylinder": {
                "axis": [1, 0, 0], "center": [50, 0, 0], "radius": 20, "length": 100 } });
        },
    ))
    .unwrap();
    assert!(close(radii(&j).safe_r, 25.0), "{:?}", radii(&j));
}

/// The stock and the workpiece-frame fixtures lie within a given `safe_r`, so the part turns
/// freely under a tool on the clearance surface; the message names what reaches past it.
#[test]
fn a_safe_r_inside_the_material_is_an_error_at_it() {
    let at = "/setups/0/clearance/cylinder/safe_r";
    let set = |r: f64| {
        job(machine(|_| {}), move |v| {
            v["setups"][0]["clearance"] = json!({ "cylinder": { "safe_r": r } })
        })
    };
    assert_eq!(errors(&set(21.0)), one("invalid_value", at));
    assert!(errors(&set(21.3)).is_empty());
    let chuck = job(machine(|_| {}), |v| {
        v["setups"][0]["clearance"] = json!({ "cylinder": { "safe_r": 30 } });
        v["setups"][0]["fixtures"] = json!([{ "name": "chuck",
            "shape": { "box": { "min": [-20, -30, -30], "max": [0, 30, 30] } } }]);
    });
    let e = parse(&chuck).unwrap_err();
    assert_eq!(
        (e[0].code, e[0].location.to_string()),
        ("invalid_value", at.to_owned())
    );
    assert!(e[0].message.contains("fixture `chuck`"), "{}", e[0].message);
    // A machine-frame fixture does not turn with the part: it is not bound by `safe_r`.
    let machine_frame = job(machine(|_| {}), |v| {
        v["setups"][0]["clearance"] = json!({ "cylinder": { "safe_r": 30 } });
        v["setups"][0]["fixtures"] = json!([{ "name": "vise", "frame": "machine",
            "shape": { "box": { "min": [-20, -300, -30], "max": [0, 300, 30] } } }]);
    });
    assert!(errors(&machine_frame).is_empty());
}

/// Hostile radii: zero, negative and non-finite ones are errors at their fields, never a panic
/// or a default.
#[test]
fn radii_must_be_finite_and_above_zero() {
    for field in ["safe_r", "clearance_r"] {
        for v in [json!(0), json!(-5)] {
            let j = job(machine(|_| {}), |j| {
                j["setups"][0]["clearance"] = json!({ "cylinder": { field: v.clone() } })
            });
            let e = errors(&j);
            assert!(
                e.contains(&(
                    "invalid_value",
                    format!("/setups/0/clearance/cylinder/{field}")
                )),
                "{field} {v}: {e:?}"
            );
        }
    }
    // JSON has no NaN or infinity; a job built in code can hold them.
    let mut j = parse(&job(machine(|_| {}), |_| {})).unwrap();
    for bad in [f64::NAN, f64::INFINITY] {
        j.setups[0].clearance = Clearance::Cylinder {
            clearance_r: Some(bad),
            safe_r: Some(bad),
        };
        let e: Vec<_> = j
            .validate(&BTreeMap::new())
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect();
        assert_eq!(
            e,
            vec![
                (
                    "invalid_value",
                    "/setups/0/clearance/cylinder/clearance_r".to_owned()
                ),
                (
                    "invalid_value",
                    "/setups/0/clearance/cylinder/safe_r".to_owned()
                ),
            ],
            "{bad}"
        );
    }
    // An overflowing number does not parse.
    let text = job(machine(|_| {}), |_| {})
        .to_string()
        .replace("\"cylinder\":{}", "\"cylinder\":{\"safe_r\":1e999}");
    assert!(text.contains("1e999"));
    assert!(Job::from_json(&text, &BTreeMap::new()).is_err());
}

/// The workholding's joint exists, is rotary, turns the part and is mounted.
#[test]
fn the_joint_exists_is_part_side_and_mounted() {
    let ja = "/setups/0/workholding/rotary/joint";
    let with = |joint: &str| {
        let joint = joint.to_owned();
        job(machine(|_| {}), move |v| {
            v["setups"][0]["workholding"] = json!({ "rotary": { "joint": joint } })
        })
    };
    assert_eq!(errors(&with("B")), one("unknown_reference", ja));
    assert_eq!(errors(&with("X")), one("invalid_value", ja));
    // A rotary axis on the tool side turns the tool, not the part.
    let head = job(
        machine(|m| {
            m["kinematics"] = json!({ "part_side": [], "tool_side": ["X", "Y", "Z", "A"] })
        }),
        |_| {},
    );
    assert_eq!(errors(&head), one("invalid_value", ja));
    let off = job(machine(|_| {}), |v| {
        v["setups"][0]["rotary_mounted"] = json!(false)
    });
    assert_eq!(
        errors(&off),
        one("invalid_value", "/setups/0/rotary_mounted")
    );
}

/// Rotary workholding with a cylinder clearance, table workholding with a plane; cylinder stock
/// with rotary workholding.
#[test]
fn the_clearance_and_the_stock_go_with_the_workholding() {
    let plane = job(machine(|_| {}), |v| {
        v["setups"][0]["clearance"] = json!({ "plane": {} })
    });
    assert_eq!(
        errors(&plane),
        one("invalid_value", "/setups/0/clearance/plane")
    );
    let table = job(machine(|_| {}), |v| {
        v["setups"][0]["workholding"] = json!("table")
    });
    assert_eq!(
        errors(&table),
        one("invalid_value", "/setups/0/clearance/cylinder")
    );
    let round = job(machine(|_| {}), |v| {
        v["setups"][0]["workholding"] = json!("table");
        v["setups"][0]["clearance"] = json!({ "plane": {} });
        v["setups"][0]["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [50, 0, 0], "radius": 20, "length": 100 } });
    });
    assert_eq!(
        errors(&round),
        one("unsupported_axis_mode", "/setups/0/stock/shape/cylinder")
    );
    let bad = job(machine(|_| {}), |v| {
        v["setups"][0]["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 1, 0], "center": [50, 0, 0], "radius": 0, "length": -1 } });
    });
    assert_eq!(
        errors(&bad),
        vec![
            (
                "invalid_value",
                "/setups/0/stock/shape/cylinder/axis".to_owned()
            ),
            (
                "invalid_value",
                "/setups/0/stock/shape/cylinder/radius".to_owned()
            ),
            (
                "invalid_value",
                "/setups/0/stock/shape/cylinder/length".to_owned()
            ),
        ]
    );
}

/// D44: only a removable unit comes off the table; a table setup may leave it off then.
#[test]
fn only_a_removable_unit_is_unmounted() {
    let table = |m: Value| {
        job(m, |v| {
            v["setups"][0]["workholding"] = json!("table");
            v["setups"][0]["clearance"] = json!({ "plane": {} });
            v["setups"][0]["rotary_mounted"] = json!(false);
        })
    };
    assert!(errors(&table(machine(|_| {}))).is_empty());
    let fixed = table(machine(|m| {
        m["axes"][3].as_object_mut().unwrap().remove("removable");
    }));
    assert_eq!(
        errors(&fixed),
        one("invalid_value", "/setups/0/rotary_mounted")
    );
    // The body is a box: finite, its max above its min.
    let bad = job(
        machine(|m| {
            m["axes"][3]["body"] = json!({ "box": { "min": [0, 0, 0], "max": [10, 0, 10] } })
        }),
        |_| {},
    );
    assert_eq!(
        errors(&bad),
        one("invalid_value", "/machine/inline/axes/3/body/box/max")
    );
}

/// D63: the WCS origin lies on the axis. Where the machine places it (`wcs_hint`), off the
/// pivot line is an error at the origin; a measured pivot through it is fine.
#[test]
fn the_origin_lies_on_the_axis() {
    let off = job(
        machine(|m| m["wcs_hint"]["G54"] = json!([150, 150, -30])),
        |_| {},
    );
    assert_eq!(errors(&off), one("invalid_value", "/setups/0/wcs/origin"));
    let measured = job(
        machine(|m| m["wcs_hint"]["G54"] = json!([150, 150, -30])),
        |v| {
            v["setups"][0]["workholding"] =
                json!({ "rotary": { "joint": "A", "pivot": [0, 150, -30] } })
        },
    );
    assert!(errors(&measured).is_empty());
    // Within the post's resolution.
    let near = job(
        machine(|m| m["wcs_hint"]["G54"] = json!([150, 150.0005, -40])),
        |_| {},
    );
    assert!(errors(&near).is_empty());
    // No hint, nothing to check against: the operator zeroes on the axis.
    let none = job(
        machine(|m| {
            m.as_object_mut().unwrap().remove("wcs_hint");
        }),
        |_| {},
    );
    assert!(errors(&none).is_empty());
}

/// The chain of a rotary setup turns the part about the WCS origin (D63): no `wcs_hint` is
/// needed for its joint, where the plain chain refuses a rotary axis without one.
#[test]
fn a_rotary_setups_chain_turns_about_the_origin() {
    let m: Machine = serde_json::from_value(machine(|m| {
        m.as_object_mut().unwrap().remove("wcs_hint");
    }))
    .unwrap();
    assert!(m.chain(None).is_err());
    let rotary = Workholding::Rotary {
        joint: "A".into(),
        pivot: None,
    };
    let c = m.setup_chain(&rotary, None).unwrap();
    assert!(c.has_rotary());
    let a = c.joints().iter().find(|j| j.name == "A").unwrap();
    match &a.kind {
        pathcraft_kin::JointKind::Rotary { pivot, .. } => {
            assert_eq!(*pivot, pathcraft_geom::Vec3::ZERO)
        }
        other => panic!("{other:?}"),
    }
    // With the origin known, the setup's joint still turns about it; the linear limits move.
    let c = m.setup_chain(&rotary, Some([150.0, 150.0, -40.0])).unwrap();
    let a = c.joints().iter().find(|j| j.name == "A").unwrap();
    assert!(
        matches!(&a.kind, pathcraft_kin::JointKind::Rotary { pivot, .. } if *pivot == pathcraft_geom::Vec3::ZERO)
    );
    // Table workholding: the plain chain.
    assert_eq!(
        m.setup_chain(&Workholding::Table, Some([150.0, 150.0, -40.0])),
        m.chain(Some([150.0, 150.0, -40.0]))
    );
}

/// Indexed operations (M6.11): an operation of a rotary setup states the angle of the setup's
/// joint and validates; a table setup, another joint, a machine with two rotary axes are
/// `unsupported_axis_mode` (rule 7); an angle outside the axis's range, not finite or missing is
/// an error at its pointer.
#[test]
fn an_indexed_operation_names_the_setups_joint_at_an_angle_in_its_range() {
    let indexed = |joints: Value| {
        move |v: &mut Value| {
            v["setups"][0]["operations"][0]["tool_axis"] =
                json!({ "indexed": { "joints": joints } })
        }
    };
    let at = "/setups/0/operations/0/tool_axis/indexed";
    for deg in [0.0, 90.0, -45.0, 270.0] {
        let v = job(machine(|_| {}), indexed(json!({ "A": deg })));
        assert_eq!(errors(&v), vec![], "{deg}");
        let j = parse(&v).unwrap();
        assert_eq!(
            j.setups[0].operations[0].tool_axis,
            ToolAxis::Indexed {
                joints: BTreeMap::from([("A".to_owned(), deg)])
            }
        );
    }
    // A table setup machines with +Z only.
    let table = job(machine(|_| {}), |v| {
        indexed(json!({ "A": 90 }))(v);
        v["setups"][0]["workholding"] = json!("table");
        v["setups"][0]["clearance"] = json!({ "plane": {} });
    });
    assert_eq!(errors(&table), one("unsupported_axis_mode", at));
    // Another joint than the setup's, besides it or instead of it.
    let b = job(machine(|_| {}), indexed(json!({ "A": 90, "B": 10 })));
    assert_eq!(
        errors(&b),
        one("unsupported_axis_mode", &format!("{at}/joints/B"))
    );
    let only_b = job(machine(|_| {}), indexed(json!({ "B": 10 })));
    let e = errors(&only_b);
    assert!(
        e.contains(&("unsupported_axis_mode", format!("{at}/joints/B")))
            && e.contains(&("invalid_value", format!("{at}/joints"))),
        "{e:?}"
    );
    assert_eq!(
        errors(&job(machine(|_| {}), indexed(json!({})))),
        one("invalid_value", &format!("{at}/joints"))
    );
    // Outside a limited range, or beyond any program.
    let limited = machine(|m| m["axes"][3]["range"] = json!({ "min": -90, "max": 90 }));
    assert_eq!(
        errors(&job(limited.clone(), indexed(json!({ "A": 120 })))),
        one("invalid_value", &format!("{at}/joints/A"))
    );
    assert_eq!(errors(&job(limited, indexed(json!({ "A": -90 })))), vec![]);
    assert_eq!(
        errors(&job(machine(|_| {}), indexed(json!({ "A": 1e12 })))),
        one("invalid_value", &format!("{at}/joints/A"))
    );
    // A machine with a second rotary axis.
    let five = machine(|m| {
        m["axes"].as_array_mut().unwrap().push(json!({
            "kind": "rotary", "name": "C", "dir": [0, 0, 1], "pivot": [0, 150, -40],
            "range": "continuous", "max_feed": 7200, "max_accel": 3600
        }));
        m["kinematics"]["part_side"] = json!(["A", "C"]);
    });
    assert_eq!(
        errors(&job(five, indexed(json!({ "A": 90 })))),
        one("unsupported_axis_mode", at)
    );
}
