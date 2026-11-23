//! Nesting in the job format (`setups[].nesting`, `parts[].nest_rotations`): round trips, a
//! job without it unchanged, and every validation error at its JSON pointer.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn library() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

/// A sheet 200 × 100 × 6 mm with a drawing profiled out of it.
fn base() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat3",
            "tool": {
                "number": 1, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "tag",
            "source": { "path": "tag.dxf", "sha256": "0".repeat(64), "format": "dxf" }
        }],
        "setups": [{
            "id": "sheet",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [200, 100, 6] } },
                "material": { "wood": { "kind": "plywood" } }
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "cut-out",
                "tool": "flat3",
                "kind": { "profile": {} },
                "feeds": { "rpm": 18000, "cut": 900, "plunge": 300 },
                "heights": { "bottom": -6 }
            }]
        }]
    })
}

fn nested() -> Value {
    let mut v = base();
    v["parts"][0]["nest_rotations"] = json!([0, 90, 180, 270]);
    v["setups"][0]["nesting"] = json!({
        "gap": 2,
        "keep_outs": [{ "name": "clamp", "shape": { "box": { "min": [0, 0, 0], "max": [20, 20, 20] } } }],
        "flaws": [{ "shape": { "box": { "min": [150, 60, 0], "max": [160, 70, 6] } } }],
        "instances": [
            { "id": "tag-1", "part": "tag", "placement": { "offset": [30, 10, 0] } },
            { "id": "tag-2", "part": "tag", "placement": { "offset": [120, 10, 0], "rotation_deg": 90 } },
            { "id": "tag-3", "part": "tag" }
        ]
    });
    v
}

fn parse(v: &Value) -> Result<Job, Vec<DataError>> {
    Job::from_json(&v.to_string(), &library())
}

/// (code, pointer) of every error of [`nested`] after `edit`.
fn errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = nested();
    edit(&mut v);
    match parse(&v) {
        Ok(_) => vec![],
        Err(es) => es
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

/// (code, pointer) of every error of the typed job of [`nested`] after `edit` (for values
/// JSON cannot hold: NaN and the infinities).
fn typed_errors(edit: impl Fn(&mut Job)) -> Vec<(&'static str, String)> {
    let mut job = parse(&nested()).unwrap();
    edit(&mut job);
    job.validate(&library())
        .into_iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

fn one(code: &'static str, pointer: &str) -> Vec<(&'static str, String)> {
    vec![(code, pointer.to_owned())]
}

const INSTANCES: &str = "/setups/0/nesting/instances";

#[test]
fn a_nested_job_parses_with_its_defaults() {
    let job = parse(&nested()).unwrap();
    assert_eq!(
        job.parts[0].nest_rotations,
        Some(vec![0.0, 90.0, 180.0, 270.0])
    );
    let n = job.setups[0].nesting.as_ref().unwrap();
    assert_eq!(n.gap, 2.0);
    assert_eq!(n.keep_outs[0].name, "clamp");
    assert_eq!(n.flaws[0].name, "");
    assert_eq!(n.instances.len(), 3);
    let second = &n.instances[1];
    assert_eq!((second.id.as_str(), second.part.as_str()), ("tag-2", "tag"));
    assert_eq!(
        second.placement,
        Placement {
            offset: [120.0, 10.0, 0.0],
            rotation_deg: 90.0,
            axis: [0.0, 0.0, 1.0],
        }
    );
    // An instance without a placement lies where the part lies.
    assert!(n.instances[2].placement.is_identity());
    assert_eq!(n.instances[2].placement, Placement::default());
    let of_tag: Vec<usize> = job.setups[0].instances_of("tag").map(|(k, _)| k).collect();
    assert_eq!(of_tag, [0, 1, 2]);
    assert_eq!(job.setups[0].instances_of("other").count(), 0);
}

#[test]
fn a_nested_job_round_trips() {
    let job = parse(&nested()).unwrap();
    let text = job.to_json();
    let again = Job::from_json(&text, &library()).unwrap();
    assert_eq!(again, job);
    assert_eq!(again.to_json(), text);
    // Defaults stay out of the file.
    let v: Value = serde_json::from_str(&text).unwrap();
    let instances = &v["setups"][0]["nesting"]["instances"];
    assert_eq!(
        instances[1]["placement"],
        json!({ "offset": [120.0, 10.0, 0.0], "rotation_deg": 90.0 })
    );
    assert_eq!(instances[2], json!({ "id": "tag-3", "part": "tag" }));
    assert_eq!(
        v["setups"][0]["nesting"]["flaws"][0].get("name"),
        None,
        "{text}"
    );
}

/// D27: a job written before nesting reads as it did and is written back without a trace of
/// it, byte for byte.
#[test]
fn a_job_without_nesting_is_unchanged() {
    let job = parse(&base()).unwrap();
    assert_eq!(job.setups[0].nesting, None);
    assert_eq!(job.parts[0].nest_rotations, None);
    let text = job.to_json();
    assert!(!text.contains("nest"), "{text}");
    let before: Value = serde_json::from_str(&text).unwrap();
    assert!(before["setups"][0].get("nesting").is_none());
    assert!(before["parts"][0].get("nest_rotations").is_none());
    assert_eq!(Job::from_json(&text, &library()).unwrap().to_json(), text);
    // An empty nesting is valid and changes nothing of the setup.
    let mut v = base();
    v["setups"][0]["nesting"] = json!({});
    let empty = parse(&v).unwrap();
    assert_eq!(empty.setups[0].nesting, Some(Nesting::default()));
    assert_eq!(empty.setups[0].operations, job.setups[0].operations);
}

#[test]
fn an_unknown_field_of_the_nesting_is_refused() {
    for edit in [
        (|v: &mut Value| v["setups"][0]["nesting"]["spacing"] = json!(1)) as fn(&mut Value),
        |v| v["setups"][0]["nesting"]["instances"][0]["count"] = json!(2),
        |v| v["setups"][0]["nesting"]["instances"][0]["placement"]["mirror"] = json!(true),
    ] {
        let e = errors(edit);
        assert_eq!(e.len(), 1, "{e:?}");
        assert_eq!(e[0].0, code::PARSE);
    }
}

#[test]
fn a_negative_gap_is_refused() {
    let at = "/setups/0/nesting/gap";
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["gap"] = json!(-0.5)),
        one(code::INVALID_VALUE, at)
    );
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["gap"] = json!(0)),
        vec![]
    );
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            typed_errors(|j| j.setups[0].nesting.as_mut().unwrap().gap = bad),
            one(code::INVALID_VALUE, at)
        );
    }
}

#[test]
fn a_duplicate_instance_id_is_refused() {
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["instances"][2]["id"] = json!("tag-1")),
        one(code::DUPLICATE_ID, &format!("{INSTANCES}/2/id"))
    );
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["instances"][0]["id"] = json!("a b")),
        one(code::INVALID_VALUE, &format!("{INSTANCES}/0/id"))
    );
    // Instance ids are unique in the whole job, like operation ids.
    let e = errors(|v| {
        let mut second = v["setups"][0].clone();
        second["id"] = json!("sheet-2");
        second["operations"][0]["id"] = json!("cut-out-2");
        v["setups"].as_array_mut().unwrap().push(second);
    });
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(
        e.iter()
            .all(|(c, p)| *c == code::DUPLICATE_ID && p.starts_with("/setups/1/nesting/instances/")),
        "{e:?}"
    );
}

#[test]
fn an_instance_of_a_part_the_job_lacks_is_refused() {
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["instances"][1]["part"] = json!("label")),
        one(code::UNKNOWN_REFERENCE, &format!("{INSTANCES}/1/part"))
    );
}

#[test]
fn a_placement_that_is_not_finite_is_refused() {
    fn place(j: &mut Job) -> &mut Placement {
        &mut j.setups[0].nesting.as_mut().unwrap().instances[1].placement
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            typed_errors(|j| place(j).offset[0] = bad),
            one(
                code::INVALID_VALUE,
                &format!("{INSTANCES}/1/placement/offset")
            )
        );
        assert_eq!(
            typed_errors(|j| place(j).rotation_deg = bad),
            one(
                code::INVALID_VALUE,
                &format!("{INSTANCES}/1/placement/rotation_deg")
            )
        );
        assert_eq!(
            typed_errors(|j| place(j).axis[2] = bad),
            one(
                code::INVALID_VALUE,
                &format!("{INSTANCES}/1/placement/axis")
            )
        );
    }
    // JSON itself holds no such number.
    let text = nested().to_string().replace("120", "1e999");
    assert!(Job::from_json(&text, &library()).is_err());
}

#[test]
fn a_rotation_the_part_does_not_allow_is_refused() {
    let at = format!("{INSTANCES}/1/placement/rotation_deg");
    assert_eq!(
        errors(
            |v| v["setups"][0]["nesting"]["instances"][1]["placement"]["rotation_deg"] = json!(45)
        ),
        one(code::INVALID_VALUE, &at)
    );
    // The same turn up to full turns is allowed.
    for same in [450, -270, 0, -90, 360] {
        assert_eq!(
            errors(
                |v| v["setups"][0]["nesting"]["instances"][1]["placement"]["rotation_deg"] =
                    json!(same)
            ),
            vec![],
            "{same}"
        );
    }
    // A part without the field allows any turn.
    assert_eq!(
        errors(|v| {
            v["parts"][0]
                .as_object_mut()
                .unwrap()
                .remove("nest_rotations");
            v["setups"][0]["nesting"]["instances"][1]["placement"]["rotation_deg"] = json!(33.3);
        }),
        vec![]
    );
    // A part that allows one turn only: the instances without a turn pass, the turned one not.
    assert_eq!(
        errors(|v| v["parts"][0]["nest_rotations"] = json!([0])),
        one(code::INVALID_VALUE, &at)
    );
}

#[test]
fn the_allowed_rotations_are_checked() {
    assert_eq!(
        errors(|v| {
            v["parts"][0]["nest_rotations"] = json!([]);
            v["setups"][0]["nesting"]["instances"] = json!([]);
        }),
        one(code::INVALID_VALUE, "/parts/0/nest_rotations")
    );
    assert_eq!(
        typed_errors(|j| j.parts[0].nest_rotations = Some(vec![90.0, f64::NAN, 0.0])),
        one(code::INVALID_VALUE, "/parts/0/nest_rotations/1")
    );
}

/// Rule 7: the axis is part of the format; this build places about +Z only and says so.
#[test]
fn a_placement_about_another_axis_is_unsupported() {
    let at = format!("{INSTANCES}/0/placement/axis");
    assert_eq!(
        errors(|v| v["setups"][0]["nesting"]["instances"][0]["placement"] =
            json!({ "offset": [0, 10, 5], "axis": [1, 0, 0] })),
        one(code::UNSUPPORTED_AXIS_MODE, &at)
    );
    assert_eq!(
        errors(
            |v| v["setups"][0]["nesting"]["instances"][0]["placement"]["axis"] = json!([0, 0, 2])
        ),
        one(code::INVALID_VALUE, &at)
    );
    // The default axis stays out of the file.
    let v: Value = serde_json::from_str(&parse(&nested()).unwrap().to_json()).unwrap();
    let placement = &v["setups"][0]["nesting"]["instances"][1]["placement"];
    assert!(placement.get("axis").is_none(), "{placement}");
}

#[test]
fn a_placement_that_leaves_the_plane_of_the_stock_is_refused() {
    assert_eq!(
        errors(
            |v| v["setups"][0]["nesting"]["instances"][0]["placement"]["offset"] =
                json!([30, 10, 1])
        ),
        one(
            code::INVALID_VALUE,
            &format!("{INSTANCES}/0/placement/offset")
        )
    );
}

#[test]
fn keep_outs_and_flaws_are_checked() {
    for field in ["keep_outs", "flaws"] {
        let at = format!("/setups/0/nesting/{field}/0/shape/box");
        assert_eq!(
            errors(
                |v| v["setups"][0]["nesting"][field][0]["shape"]["box"]["max"] = json!([200, 0, 6])
            ),
            one(code::INVALID_VALUE, &format!("{at}/max")),
            "{field}"
        );
        let e = typed_errors(|j| {
            let n = j.setups[0].nesting.as_mut().unwrap();
            let list = if field == "flaws" {
                &mut n.flaws
            } else {
                &mut n.keep_outs
            };
            let FixtureShape::Box { min, .. } = &mut list[0].shape;
            min[1] = f64::NAN;
        });
        assert_eq!(e, one(code::INVALID_VALUE, &format!("{at}/min")), "{field}");
    }
}

/// Instances are placed on a stock of a given size; a stock taken from the part they place
/// would follow them.
#[test]
fn instances_on_a_stock_from_the_part_are_unsupported() {
    let from_part = |v: &mut Value| {
        v["setups"][0]["stock"]["shape"] = json!({ "from_part": { "part": "tag", "offset": 5 } });
    };
    assert_eq!(
        errors(from_part),
        one(code::UNSUPPORTED, "/setups/0/stock/shape/from_part")
    );
    // Parameters alone, without an instance, say nothing about the stock.
    assert_eq!(
        errors(|v| {
            from_part(v);
            v["setups"][0]["nesting"]["instances"] = json!([]);
        }),
        vec![]
    );
}

/// An index selection names curves of the part's file; over several instances it is refused
/// (rule 2), over one instance it reads as it does without nesting.
#[test]
fn an_index_selection_over_several_instances_is_unsupported() {
    let select = |v: &mut Value| {
        v["setups"][0]["operations"][0]["geometry"] = json!({ "select": { "curves": [0] } });
    };
    assert_eq!(
        errors(select),
        one(code::UNSUPPORTED, "/setups/0/operations/0/geometry/select")
    );
    assert_eq!(
        errors(|v| {
            select(v);
            v["setups"][0]["nesting"]["instances"]
                .as_array_mut()
                .unwrap()
                .truncate(1);
        }),
        vec![]
    );
    // `all` (the default) takes every instance.
    assert_eq!(errors(|_| {}), vec![]);
}

#[test]
fn too_many_instances_are_refused() {
    let e = typed_errors(|j| {
        let n = j.setups[0].nesting.as_mut().unwrap();
        let like = n.instances[2].clone();
        n.instances = (0..=MAX_INSTANCES)
            .map(|k| Instance {
                id: format!("i{k}"),
                ..like.clone()
            })
            .collect();
    });
    assert_eq!(e, one(code::TOO_LARGE, INSTANCES));
}

/// Renaming a part takes its instances along.
#[test]
fn renaming_a_part_renames_its_instances() {
    let mut job = parse(&nested()).unwrap();
    assert_eq!(
        job.references(ItemKind::Part, "tag"),
        [
            format!("{INSTANCES}/0/part"),
            format!("{INSTANCES}/1/part"),
            format!("{INSTANCES}/2/part"),
        ]
    );
    let changed = job.rename(ItemKind::Part, "tag", "label").unwrap();
    assert_eq!(changed.len(), 4);
    let n = job.setups[0].nesting.as_ref().unwrap();
    assert!(n.instances.iter().all(|i| i.part == "label"));
    assert!(job.validate(&library()).is_empty());
}
