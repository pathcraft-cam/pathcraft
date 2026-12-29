//! Tool axes that turn while they cut, in the job format (M7.5; architecture §12.1, D69):
//! `wrapped` with its joint and optional `radius`, `simultaneous` with its policy, and the
//! operation kinds `rotary_rough` and `rotary_finish`. A valid job reads, validates and writes
//! back as read; every refusal is an error at its JSON pointer. The format change is additive
//! (D27): a job without the new fields writes none of them.
//!
//! The machine is crates/job/tests/rotary.rs's: the generic router with a rotary axis A of
//! direction +X, its pivot line through the G54 origin.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machine() -> Value {
    let mut m: Value = serde_json::from_str(MACHINE).unwrap();
    m.as_object_mut().unwrap().remove("$schema");
    m["id"] = json!("router-4");
    m["axes"].as_array_mut().unwrap().push(json!({
        "kind": "rotary", "name": "A", "dir": [1, 0, 0], "pivot": [0, 150, -40],
        "range": "continuous", "max_feed": 7200, "max_accel": 3600
    }));
    m["kinematics"]["part_side"] = json!(["A"]);
    m
}

const OP: &str = "/setups/0/operations/0";

/// A rotary setup on cylinder stock of radius 15 on the A axis (the WCS origin on it), a
/// drawing `d` and a solid `p`, and one operation: a profile of the drawing wrapped about A.
fn job(edit: impl Fn(&mut Value)) -> Value {
    let mut v = json!({
        "schema": "pathcraft.job/1",
        "machine": { "inline": machine() },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 2, "center_cutting": true } }],
        "parts": [
            { "id": "d", "source": { "path": "d.dxf", "sha256": "0".repeat(64), "format": "dxf" } },
            { "id": "p", "source": { "path": "p.stl", "sha256": "1".repeat(64), "format": "stl" } }
        ],
        "setups": [{
            "id": "s",
            "stock": { "shape": { "cylinder": {
                "axis": [1, 0, 0], "center": [50, 0, 0], "radius": 15, "length": 100 } },
                "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "operations": [{ "id": "op", "tool": "t", "kind": { "profile": {} },
                             "tool_axis": { "wrapped": { "joint": "A" } },
                             "geometry": { "part": "d" },
                             "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
                             "heights": { "bottom": -1 } }]
        }]
    });
    edit(&mut v);
    v
}

/// The job's operation turned into `kind` of the solid with the radial simultaneous axis.
fn rotary(kind: Value) -> impl Fn(&mut Value) {
    move |v: &mut Value| {
        let op = &mut v["setups"][0]["operations"][0];
        op["kind"] = kind.clone();
        op["tool_axis"] = json!({ "simultaneous": { "policy": "radial" } });
        op["geometry"] = json!({ "part": "p" });
        op.as_object_mut().unwrap().remove("heights");
    }
}

fn parse(v: &Value) -> Result<Job, Vec<DataError>> {
    Job::from_json(&v.to_string(), &BTreeMap::new())
}

/// (code, pointer) of every error.
fn errors(v: &Value) -> Vec<(&'static str, String)> {
    located(parse(v).err().unwrap_or_default())
}

fn located(es: Vec<DataError>) -> Vec<(&'static str, String)> {
    es.into_iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

fn one(code: &'static str, pointer: &str) -> Vec<(&'static str, String)> {
    vec![(code, format!("{OP}{pointer}"))]
}

/// The job's errors after `edit` on the parsed job: for values JSON cannot hold (NaN, ∞).
fn errors_of(edit: impl Fn(&mut Job)) -> Vec<(&'static str, String)> {
    let mut j = parse(&job(|_| {})).unwrap();
    edit(&mut j);
    located(j.validate(&BTreeMap::new()))
}

/// Written back as read, and read again to the same job.
fn round_trips(v: &Value) -> Value {
    let j = parse(v).unwrap();
    let text = j.to_json();
    let again = parse(&serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(again, j);
    assert_eq!(again.to_json(), text);
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_wrapped_drawing_validates_and_round_trips() {
    let written = round_trips(&job(|_| {}));
    // No `radius` given, none written (D27).
    assert_eq!(
        written["setups"][0]["operations"][0]["tool_axis"],
        json!({ "wrapped": { "joint": "A" } })
    );
    let j = parse(&job(|_| {})).unwrap();
    assert_eq!(
        j.setups[0].operations[0].tool_axis,
        ToolAxis::Wrapped {
            joint: "A".into(),
            radius: None
        }
    );
    // With a radius, on box stock: written as given.
    let given = job(|v| {
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
        v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "wrapped": { "joint": "A", "radius": 12.5 } });
    });
    let written = round_trips(&given);
    assert_eq!(
        written["setups"][0]["operations"][0]["tool_axis"],
        json!({ "wrapped": { "joint": "A", "radius": 12.5 } })
    );
    // Every kind that wraps validates; laser kinds are left to their head (tests/laser_ops.rs).
    for kind in [
        json!({ "pocket": {} }),
        json!({ "drill": {} }),
        json!({ "engrave": {} }),
    ] {
        let v = job(|v| v["setups"][0]["operations"][0]["kind"] = kind.clone());
        assert_eq!(errors(&v), vec![], "{kind}");
    }
}

#[test]
fn a_rotary_operation_validates_and_round_trips() {
    for kind in [
        json!({ "rotary_finish": { "stepover": 0.5 } }),
        json!({ "rotary_finish": { "stepover": 6, "passes": "along" } }),
        json!({ "rotary_rough": {} }),
        json!({ "rotary_rough": { "stepover": 1, "passes": "along" } }),
    ] {
        let v = job(rotary(kind.clone()));
        let written = round_trips(&v);
        let op = &written["setups"][0]["operations"][0];
        assert_eq!(
            op["tool_axis"],
            json!({ "simultaneous": { "policy": "radial" } })
        );
        assert_eq!(
            serde_json::from_value::<OpKind>(op["kind"].clone()).unwrap(),
            serde_json::from_value::<OpKind>(kind).unwrap()
        );
    }
    let j = parse(&job(rotary(json!({ "rotary_rough": {} })))).unwrap();
    assert_eq!(
        j.setups[0].operations[0].kind,
        OpKind::RotaryRough(RotaryRough {
            stepover: POCKET_STEPOVER,
            passes: RotaryPasses::Around
        })
    );
    assert!(j.setups[0].operations[0].kind.needs_solid());
    assert_eq!(
        SimultaneousPolicy::parse("radial"),
        Some(SimultaneousPolicy::Radial)
    );
}

/// The joint is the setup's own: missing, unknown to the machine, or another axis.
#[test]
fn a_wrapped_joint_that_is_not_the_setups_is_refused_at_it() {
    let joint = |j: &'static str| {
        job(move |v| v["setups"][0]["operations"][0]["tool_axis"]["wrapped"]["joint"] = json!(j))
    };
    assert_eq!(
        errors(&joint("")),
        one(code::INVALID_VALUE, "/tool_axis/wrapped/joint")
    );
    assert_eq!(
        errors(&joint("B")),
        one(code::UNKNOWN_REFERENCE, "/tool_axis/wrapped/joint")
    );
    // A linear axis of the machine is no rotary joint of the setup.
    assert_eq!(
        errors(&joint("X")),
        one(code::UNSUPPORTED_AXIS_MODE, "/tool_axis/wrapped/joint")
    );
    // A missing `joint` field is a parse error with its line.
    let v = job(|v| {
        v["setups"][0]["operations"][0]["tool_axis"] = json!({ "wrapped": {} });
    });
    let e = parse(&v).unwrap_err();
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].code, code::PARSE);
    assert!(e[0].message.contains("missing field `joint`"), "{e:?}");
}

#[test]
fn a_wrapped_or_simultaneous_axis_on_a_table_setup_is_unsupported() {
    let table = |v: &mut Value| {
        v["setups"][0]["workholding"] = json!("table");
        v["setups"][0]["clearance"] = json!({ "plane": {} });
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
    };
    assert_eq!(
        errors(&job(table)),
        one(code::UNSUPPORTED_AXIS_MODE, "/tool_axis/wrapped")
    );
    let v = job(|v| {
        table(v);
        rotary(json!({ "rotary_finish": { "stepover": 1 } }))(v);
    });
    assert_eq!(
        errors(&v),
        one(code::UNSUPPORTED_AXIS_MODE, "/tool_axis/simultaneous")
    );
}

/// Without `radius` the wrap radius is the stock cylinder's, which must lie on the joint's axis
/// within `rotary::ON_AXIS_TOL` at both ends.
#[test]
fn a_wrap_without_radius_needs_cylinder_stock_on_the_axis() {
    let boxed = job(|v| {
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
    });
    assert_eq!(
        errors(&boxed),
        one(code::INVALID_VALUE, "/tool_axis/wrapped")
    );
    let cylinder = |center: [f64; 3], axis: [f64; 3]| {
        job(move |v| {
            v["setups"][0]["stock"]["shape"]["cylinder"]["center"] = json!(center);
            v["setups"][0]["stock"]["shape"]["cylinder"]["axis"] = json!(axis);
        })
    };
    // Shifted off the axis by 2 mm: refused, naming the distance.
    let off = cylinder([50.0, 2.0, 0.0], [1.0, 0.0, 0.0]);
    let e = parse(&off).unwrap_err();
    assert_eq!(
        located(e.clone()),
        one(code::INVALID_VALUE, "/tool_axis/wrapped")
    );
    assert!(e[0].message.contains("2.000 mm from it"), "{e:?}");
    // Just inside and just outside the bound.
    assert_eq!(
        errors(&cylinder([50.0, 0.0009, 0.0], [1.0, 0.0, 0.0])),
        vec![]
    );
    assert_eq!(
        errors(&cylinder([50.0, 0.0011, 0.0], [1.0, 0.0, 0.0])),
        one(code::INVALID_VALUE, "/tool_axis/wrapped")
    );
    // Tilted about its centre on the axis: its ends leave the axis.
    assert_eq!(
        errors(&cylinder([50.0, 0.0, 0.0], [0.96, 0.28, 0.0])),
        one(code::INVALID_VALUE, "/tool_axis/wrapped")
    );
    // A given radius makes the stock's shape and place irrelevant.
    let mut given = off.clone();
    given["setups"][0]["operations"][0]["tool_axis"]["wrapped"]["radius"] = json!(15);
    assert_eq!(errors(&given), vec![]);
    let mut given = boxed.clone();
    given["setups"][0]["operations"][0]["tool_axis"]["wrapped"]["radius"] = json!(15);
    assert_eq!(errors(&given), vec![]);
}

#[test]
fn a_wrap_radius_that_is_no_radius_is_refused_at_it() {
    for r in [json!(0), json!(-3)] {
        let v = job(|v| {
            v["setups"][0]["operations"][0]["tool_axis"]["wrapped"]["radius"] = r.clone();
        });
        assert_eq!(
            errors(&v),
            one(code::INVALID_VALUE, "/tool_axis/wrapped/radius"),
            "{r}"
        );
    }
    for r in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let e = errors_of(|j| {
            j.setups[0].operations[0].tool_axis = ToolAxis::Wrapped {
                joint: "A".into(),
                radius: Some(r),
            };
        });
        assert_eq!(
            e,
            one(code::INVALID_VALUE, "/tool_axis/wrapped/radius"),
            "{r}"
        );
    }
}

#[test]
fn a_kind_that_does_not_wrap_is_unsupported_at_the_axis() {
    for kind in [
        json!({ "facing": {} }),
        json!({ "adaptive": {} }),
        json!({ "vcarve": {} }),
        json!({ "chamfer": { "width": 1 } }),
    ] {
        let v = job(|v| v["setups"][0]["operations"][0]["kind"] = kind.clone());
        assert!(
            errors(&v).contains(&(
                code::UNSUPPORTED_AXIS_MODE,
                format!("{OP}/tool_axis/wrapped")
            )),
            "{kind}: {:?}",
            errors(&v)
        );
    }
}

#[test]
fn an_unknown_policy_is_refused_at_it() {
    let v = job(|v| {
        rotary(json!({ "rotary_finish": { "stepover": 1 } }))(v);
        v["setups"][0]["operations"][0]["tool_axis"]["simultaneous"]["policy"] = json!("tilted");
    });
    let e = parse(&v).unwrap_err();
    assert_eq!(
        located(e.clone()),
        one(code::INVALID_VALUE, "/tool_axis/simultaneous/policy")
    );
    assert!(e[0].message.contains("the policies are: radial"), "{e:?}");
}

/// `simultaneous` is for the rotary kinds, and the rotary kinds take nothing else.
#[test]
fn simultaneous_axes_and_rotary_kinds_go_together() {
    let v = job(|v| {
        v["setups"][0]["operations"][0]["tool_axis"] =
            json!({ "simultaneous": { "policy": "radial" } });
    });
    assert_eq!(
        errors(&v),
        one(code::UNSUPPORTED_AXIS_MODE, "/tool_axis/simultaneous")
    );
    for axis in [
        json!({ "fixed": [0, 0, 1] }),
        json!({ "indexed": { "joints": { "A": 90 } } }),
        json!({ "wrapped": { "joint": "A" } }),
    ] {
        for kind in [
            json!({ "rotary_finish": { "stepover": 1 } }),
            json!({ "rotary_rough": {} }),
        ] {
            let v = job(|v| {
                rotary(kind.clone())(v);
                v["setups"][0]["operations"][0]["tool_axis"] = axis.clone();
            });
            let e = errors(&v);
            let at = if axis.get("wrapped").is_some() {
                "/tool_axis/wrapped"
            } else {
                "/tool_axis"
            };
            assert!(
                e.contains(&(code::UNSUPPORTED_AXIS_MODE, format!("{OP}{at}"))),
                "{axis} {kind}: {e:?}"
            );
        }
    }
}

#[test]
fn rotary_operation_values_are_checked_at_their_fields() {
    for (kind, at) in [
        (
            json!({ "rotary_finish": { "stepover": 0 } }),
            "/kind/rotary_finish/stepover",
        ),
        (
            json!({ "rotary_finish": { "stepover": -1 } }),
            "/kind/rotary_finish/stepover",
        ),
        // Wider than the 6 mm tool.
        (
            json!({ "rotary_finish": { "stepover": 6.5 } }),
            "/kind/rotary_finish/stepover",
        ),
        (
            json!({ "rotary_rough": { "stepover": 0 } }),
            "/kind/rotary_rough/stepover",
        ),
        (
            json!({ "rotary_rough": { "stepover": 1.5 } }),
            "/kind/rotary_rough/stepover",
        ),
    ] {
        assert_eq!(
            errors(&job(rotary(kind.clone()))),
            one(code::INVALID_VALUE, at),
            "{kind}"
        );
    }
    let at_kind = |k: OpKind, at: &str| {
        let e = errors_of(|j| {
            let op = &mut j.setups[0].operations[0];
            op.kind = k.clone();
            op.tool_axis = ToolAxis::Simultaneous {
                policy: "radial".into(),
            };
            op.geometry.part = Some("p".into());
            op.heights = Heights::default();
        });
        assert_eq!(e, one(code::INVALID_VALUE, at), "{k:?}");
    };
    for x in [f64::NAN, f64::INFINITY] {
        at_kind(
            OpKind::RotaryFinish(RotaryFinish {
                stepover: x,
                passes: RotaryPasses::Around,
            }),
            "/kind/rotary_finish/stepover",
        );
        at_kind(
            OpKind::RotaryRough(RotaryRough {
                stepover: x,
                passes: RotaryPasses::Along,
            }),
            "/kind/rotary_rough/stepover",
        );
    }
    // Unknown passes are a parse error.
    let v = job(rotary(
        json!({ "rotary_finish": { "stepover": 1, "passes": "diagonal" } }),
    ));
    assert_eq!(parse(&v).unwrap_err()[0].code, code::PARSE);
    // A finish follows the part in one pass: no levels to give.
    for name in ["top", "step_down"] {
        let v = job(|v| {
            rotary(json!({ "rotary_finish": { "stepover": 1 } }))(v);
            v["setups"][0]["operations"][0]["heights"] = json!({ name: 2 });
        });
        assert_eq!(
            errors(&v),
            one(code::INVALID_VALUE, &format!("/heights/{name}")),
            "{name}"
        );
    }
}

#[test]
fn rotary_roughing_starts_from_cylinder_stock() {
    let v = job(|v| {
        rotary(json!({ "rotary_rough": {} }))(v);
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
    });
    assert_eq!(errors(&v), one(code::INVALID_VALUE, "/kind/rotary_rough"));
    // A finish takes any stock.
    let v = job(|v| {
        rotary(json!({ "rotary_finish": { "stepover": 1 } }))(v);
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
    });
    assert_eq!(errors(&v), vec![]);
}

#[test]
fn rotary_operations_machine_a_solid_with_end_mills() {
    // A drawing is no solid.
    let v = job(|v| {
        rotary(json!({ "rotary_finish": { "stepover": 1 } }))(v);
        v["setups"][0]["operations"][0]["geometry"] = json!({ "part": "d" });
    });
    assert_eq!(errors(&v), one(code::UNSUPPORTED, "/geometry/part"));
    // A V-bit is refused at the tool.
    let v = job(|v| {
        rotary(json!({ "rotary_rough": {} }))(v);
        v["tools"][0]["tool"]["cutter"] =
            json!({ "kind": "vbit", "d": 6, "angle": 90, "tip_d": 0 });
    });
    assert_eq!(errors(&v), one(code::UNSUPPORTED, "/tool"));
}

/// The stock check of `rotary_rough` runs whatever its axis: with `wrapped` on box stock both
/// the axis and the stock are reported.
#[test]
fn rotary_roughing_reports_its_stock_whatever_its_axis() {
    let v = job(|v| {
        rotary(json!({ "rotary_rough": {} }))(v);
        let op = &mut v["setups"][0]["operations"][0];
        op["tool_axis"] = json!({ "wrapped": { "joint": "A", "radius": 15 } });
        v["setups"][0]["stock"]["shape"] =
            json!({ "box": { "min": [0, -15, -15], "max": [100, 15, 15] } });
    });
    assert_eq!(
        errors(&v),
        vec![
            (code::INVALID_VALUE, format!("{OP}/kind/rotary_rough")),
            (
                code::UNSUPPORTED_AXIS_MODE,
                format!("{OP}/tool_axis/wrapped")
            ),
        ]
    );
}

/// Without the machine the axis is unknown, so the stock cylinder's place is not checked: the
/// missing machine is the one error, where the job names it.
#[test]
fn without_the_machine_the_off_axis_check_waits_for_it() {
    let v = job(|v| {
        v["machine"] = json!({ "ref": { "id": "router-4" } });
        v["setups"][0]["stock"]["shape"]["cylinder"]["center"] = json!([50, 2, 0]);
    });
    let e = errors(&v);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].1, "/machine/ref/id", "{e:?}");
    // With the machine the same stock is off the axis.
    let mut machines = BTreeMap::new();
    let m = Machine::from_json(&machine().to_string()).unwrap();
    machines.insert(m.id.clone(), m);
    let e = located(Job::from_json(&v.to_string(), &machines).unwrap_err());
    assert_eq!(e, one(code::INVALID_VALUE, "/tool_axis/wrapped"));
}

/// `min_core` (architecture §12.1; additive, D27): read and written back by the operations
/// that keep a core around the rotary axis, absent when not given, a finite distance above 0,
/// and an ignored field on every other operation.
#[test]
fn min_core_is_read_by_the_operations_that_keep_a_core() {
    fn with<'a>(edit: &'a dyn Fn(&mut Value)) -> impl Fn(&mut Value) + 'a {
        move |v: &mut Value| {
            edit(v);
            v["setups"][0]["operations"][0]["min_core"] = json!(2.5);
        }
    }
    let wrapped =
        |kind: Value| move |v: &mut Value| v["setups"][0]["operations"][0]["kind"] = kind.clone();
    for edit in [
        Box::new(wrapped(json!({ "profile": {} }))) as Box<dyn Fn(&mut Value)>,
        Box::new(wrapped(json!({ "pocket": {} }))),
        Box::new(wrapped(json!({ "engrave": {} }))),
        Box::new(rotary(json!({ "rotary_finish": { "stepover": 0.5 } }))),
        Box::new(rotary(json!({ "rotary_rough": {} }))),
    ] {
        // Not given: the default, and nothing written.
        let plain = job(&*edit);
        let j = parse(&plain).unwrap();
        let op = &j.setups[0].operations[0];
        assert!(op.reads_min_core());
        assert_eq!((op.min_core, op.core()), (None, MIN_CORE_DEFAULT));
        assert!(
            round_trips(&plain)["setups"][0]["operations"][0]
                .get("min_core")
                .is_none()
        );
        // Given: kept and written back.
        let v = job(with(&*edit));
        let op = parse(&v).unwrap().setups[0].operations[0].clone();
        assert_eq!((op.min_core, op.core()), (Some(2.5), 2.5));
        assert_eq!(
            round_trips(&v)["setups"][0]["operations"][0]["min_core"],
            json!(2.5)
        );
        // No distance: refused at the field.
        for bad in [json!(0), json!(-1)] {
            let v = job(|v: &mut Value| {
                edit(v);
                v["setups"][0]["operations"][0]["min_core"] = bad.clone();
            });
            assert_eq!(errors(&v), one(code::INVALID_VALUE, "/min_core"), "{bad}");
        }
    }
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            errors_of(|j| j.setups[0].operations[0].min_core = Some(bad)),
            one(code::INVALID_VALUE, "/min_core")
        );
    }
    // A wrapped drill may pass the axis, and a fixed-axis operation states no radius: the
    // field would read as if it took effect (D165).
    let drill = job(with(&wrapped(json!({ "drill": {} }))));
    assert_eq!(errors(&drill), one(code::IGNORED_FIELD, "/min_core"));
    let es = parse(&drill).unwrap_err();
    assert!(es[0].message.contains("`drill`"), "{}", es[0].message);
    let fixed = job(with(&|v: &mut Value| {
        v["setups"][0]["operations"][0]
            .as_object_mut()
            .unwrap()
            .remove("tool_axis");
    }));
    assert!(
        errors(&fixed).contains(&(code::IGNORED_FIELD, format!("{OP}/min_core"))),
        "{:?}",
        errors(&fixed)
    );
}
