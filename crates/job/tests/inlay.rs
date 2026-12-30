//! Inlays in the job format (D79): the plug's `vcarve.inlay` link to its pocket and the clearing
//! pockets' `pocket.clears` link to the V-carving they serve. Both are additive (D27): written
//! only when set, round-tripped, and every misuse an error at its JSON pointer.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn library() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

const POCKET: &str = "/setups/0/operations";
const PLUG: &str = "/setups/1/operations";

fn feeds() -> Value {
    json!({ "rpm": 18000, "cut": 1200, "plunge": 300 })
}

fn board(id: &str, ops: Value) -> Value {
    json!({
        "id": id,
        "stock": {
            "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 20] } },
            "material": { "wood": { "kind": "maple" } }
        },
        "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
        "operations": ops
    })
}

/// One job, two setups: the pocket board (a clearing pocket and the flat-bottom carving of the
/// design, 3 mm deep) and the plug board (a clearing pocket and the plug, carved on the design
/// placed mirrored about x = 50).
fn pair() -> Value {
    let source = json!({ "path": "design.dxf", "sha256": "0".repeat(64), "format": "dxf" });
    json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            { "id": "flat3", "tool": {
                "number": 1, "name": "3 mm flat", "cutter": { "kind": "flat", "d": 3 },
                "flute_length": 12, "shank_d": 3, "stickout": 20, "gauge_length": 50,
                "flutes": 2, "center_cutting": true } },
            { "id": "v60", "tool": {
                "number": 2, "name": "60° V-bit", "cutter": { "kind": "vbit", "d": 12, "angle": 60, "tip_d": 0 },
                "flute_length": 12, "shank_d": 6, "stickout": 25, "gauge_length": 55,
                "flutes": 2, "center_cutting": true } }
        ],
        "parts": [
            { "id": "design", "source": source },
            { "id": "design-mirrored", "source": source,
              "transform": [[-1, 0, 0, 100], [0, 1, 0, 0], [0, 0, 1, 0]] }
        ],
        "setups": [
            board("pocket-board", json!([
                { "id": "pocket-clear", "tool": "flat3", "kind": { "pocket": { "clears": "pocket" } },
                  "geometry": { "part": null }, "feeds": feeds() },
                { "id": "pocket", "tool": "v60", "kind": { "vcarve": { "flat_bottom": true } },
                  "geometry": { "part": "design" }, "feeds": feeds(), "heights": { "bottom": 17 } }
            ])),
            board("plug-board", json!([
                { "id": "plug-clear", "tool": "flat3", "kind": { "pocket": { "clears": "plug" } },
                  "feeds": feeds() },
                { "id": "plug", "tool": "v60",
                  "kind": { "vcarve": { "inlay": { "of": "pocket", "glue_gap": 0.5, "depth": 4, "margin": 5 } } },
                  "geometry": { "part": "design-mirrored" }, "feeds": feeds() }
            ]))
        ]
    })
}

/// The pair with `edit` applied, as (code, pointer) of every error.
fn errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = pair();
    // `part: null` is not a part id; the clearing pocket takes its part from the carving.
    v["setups"][0]["operations"][0]
        .as_object_mut()
        .unwrap()
        .remove("geometry");
    edit(&mut v);
    match Job::from_json(&v.to_string(), &library()) {
        Ok(_) => vec![],
        Err(es) => es
            .into_iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

fn one(code: &'static str, pointer: String) -> Vec<(&'static str, String)> {
    vec![(code, pointer)]
}

fn plug(v: &mut Value) -> &mut Value {
    &mut v["setups"][1]["operations"][1]
}

fn pocket(v: &mut Value) -> &mut Value {
    &mut v["setups"][0]["operations"][1]
}

#[test]
fn the_pair_parses_and_round_trips() {
    let mut v = pair();
    v["setups"][0]["operations"][0]
        .as_object_mut()
        .unwrap()
        .remove("geometry");
    let job = Job::from_json(&v.to_string(), &library()).unwrap();
    let OpKind::Vcarve(p) = &job.setups[1].operations[1].kind else {
        panic!("not a vcarve")
    };
    assert_eq!(
        p.inlay,
        Some(Inlay {
            of: "pocket".into(),
            glue_gap: 0.5,
            depth: 4.0,
            margin: 5.0,
        })
    );
    assert_eq!(p.start_depth, 0.0);
    assert!(!p.flat_bottom);
    let OpKind::Pocket(c) = &job.setups[1].operations[0].kind else {
        panic!("not a pocket")
    };
    assert_eq!(c.clears.as_deref(), Some("plug"));
    let written: Value = serde_json::from_str(&job.to_json()).unwrap();
    assert_eq!(
        written["setups"][1]["operations"][1]["kind"],
        json!({ "vcarve": { "inlay": { "of": "pocket", "glue_gap": 0.5, "depth": 4.0, "margin": 5.0 } } })
    );
    assert_eq!(
        written["setups"][1]["operations"][0]["kind"]["pocket"]["clears"],
        json!("plug")
    );
    assert_eq!(Job::from_json(&job.to_json(), &library()).unwrap(), job);
    // Neither link is written when unset (additive, D27).
    assert_eq!(
        written["setups"][0]["operations"][1]["kind"],
        json!({ "vcarve": { "flat_bottom": true } })
    );
    let found = job.find_op("pocket").unwrap();
    assert_eq!((found.setup, found.index), (0, 1));
    assert_eq!(found.pointer(), "/setups/0/operations/1");
    assert!(job.find_op("nothing").is_none());
    assert_eq!(
        job.op_part(&job.setups[1].operations[1]).unwrap().id,
        "design-mirrored"
    );
}

#[test]
fn the_plugs_own_values_are_positive() {
    for (field, v) in [
        ("glue_gap", 0.0),
        ("depth", -1.0),
        ("margin", 0.0),
        ("glue_gap", f64::NAN),
    ] {
        let e = errors(|j| {
            plug(j)["kind"]["vcarve"]["inlay"][field] =
                if v.is_nan() { json!(null) } else { json!(v) };
        });
        if v.is_nan() {
            // null is no number: a parse error, never a default.
            assert_eq!(e.len(), 1, "{e:?}");
            assert_eq!(e[0].0, "parse");
        } else {
            assert_eq!(
                e,
                one(
                    "invalid_value",
                    format!("{PLUG}/1/kind/vcarve/inlay/{field}")
                )
            );
        }
    }
    // A misspelt field is a parse error, never dropped.
    let e = errors(|j| plug(j)["kind"]["vcarve"]["inlay"]["glue"] = json!(0.5));
    assert_eq!(e[0].0, "parse");
    let e = errors(|j| {
        plug(j)["kind"]["vcarve"]["inlay"]
            .as_object_mut()
            .unwrap()
            .remove("margin");
    });
    assert_eq!(e[0].0, "parse");
}

#[test]
fn the_plugs_pocket_must_be_a_flat_bottom_carving_in_another_setup() {
    let of = format!("{PLUG}/1/kind/vcarve/inlay/of");
    assert_eq!(
        errors(|j| plug(j)["kind"]["vcarve"]["inlay"]["of"] = json!("nowhere")),
        one("unknown_reference", of.clone())
    );
    // The plug's own clearing pocket is in its setup, and no V-carving.
    assert_eq!(
        errors(|j| plug(j)["kind"]["vcarve"]["inlay"]["of"] = json!("plug-clear")),
        one("invalid_value", of.clone())
    );
    // Not flat-bottom: no floor for the plug's face to sit above (its clearing pocket then has
    // no floor to clear either).
    assert_eq!(
        errors(|j| pocket(j)["kind"] = json!({ "vcarve": {} })),
        vec![
            ("invalid_value", format!("{POCKET}/0/kind/pocket/clears")),
            ("invalid_value", of.clone()),
        ]
    );
    assert_eq!(
        errors(|j| pocket(j)["enabled"] = json!(false)),
        vec![
            ("invalid_value", format!("{POCKET}/0/kind/pocket/clears")),
            ("invalid_value", of.clone()),
        ]
    );
    // A pocket with a start depth: the plug's `S = Df − glue_gap` holds for a carving from the
    // stock top only.
    assert_eq!(
        errors(|j| pocket(j)["kind"]["vcarve"]["start_depth"] = json!(0.5)),
        one("invalid_value", of.clone())
    );
    // The plug's own name: in its own setup.
    assert_eq!(
        errors(|j| plug(j)["kind"]["vcarve"]["inlay"]["of"] = json!("plug")),
        one("invalid_value", of.clone())
    );
    // A pocket in the plug's setup: moved there, the pocket and the plug share one board.
    let e = errors(|j| {
        let p = j["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .remove(1);
        j["setups"][1]["operations"]
            .as_array_mut()
            .unwrap()
            .insert(0, p);
        j["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .remove(0);
        j["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "face", "tool": "flat3", "kind": { "facing": {} }, "feeds": feeds(),
                "heights": { "bottom": 19.5 }
            }));
    });
    assert_eq!(
        e,
        one("invalid_value", format!("{PLUG}/2/kind/vcarve/inlay/of"))
    );
    // A plug of a plug.
    let e = errors(|j| {
        let mut second = plug(j).clone();
        second["id"] = json!("plug-2");
        second["kind"]["vcarve"]["inlay"]["of"] = json!("plug");
        j["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(second);
    });
    assert_eq!(
        e,
        one("invalid_value", format!("{POCKET}/2/kind/vcarve/inlay/of"))
    );
}

#[test]
fn the_plug_carves_the_design_mirrored() {
    let of = format!("{PLUG}/1/kind/vcarve/inlay/of");
    // The pocket's own part.
    assert_eq!(
        errors(|j| plug(j)["geometry"]["part"] = json!("design")),
        one("invalid_value", of.clone())
    );
    // The same handedness.
    assert_eq!(
        errors(|j| j["parts"][1]["transform"] = json!([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0]])),
        one("invalid_value", of.clone())
    );
    // Both mirrored is the same handedness again.
    assert_eq!(
        errors(|j| j["parts"][0]["transform"] = json!([[1, 0, 0, 0], [0, -1, 0, 60], [0, 0, 1, 0]])),
        one("invalid_value", of.clone())
    );
    // The pocket's drawing turned face down (half a turn about X): its 3×3 determinant is
    // positive, but read along +Z it is mirrored, as the plug's is.
    assert_eq!(
        errors(
            |j| j["parts"][0]["transform"] = json!([[1, 0, 0, 0], [0, -1, 0, 60], [0, 0, -1, 0]])
        ),
        one("invalid_value", of.clone())
    );
    // Another file.
    assert_eq!(
        errors(|j| j["parts"][1]["source"]["path"] = json!("other.dxf")),
        one("invalid_value", of.clone())
    );
    // Nested instances: no single placement to pair.
    assert_eq!(
        errors(|j| j["setups"][1]["nesting"] = json!({
            "instances": [{ "id": "i1", "part": "design-mirrored" }]
        })),
        one("invalid_value", of.clone())
    );
}

#[test]
fn what_the_plug_derives_is_not_set_on_it() {
    let op = format!("{PLUG}/1");
    for (edit, at) in [
        (
            json!({ "kind": { "vcarve": { "start_depth": 2.5 } } }),
            "kind/vcarve/start_depth",
        ),
        (
            json!({ "kind": { "vcarve": { "flat_bottom": true } } }),
            "kind/vcarve/flat_bottom",
        ),
        (json!({ "heights": { "bottom": 16 } }), "heights/bottom"),
        (
            json!({ "geometry": { "select": { "regions": [0] } } }),
            "geometry/select",
        ),
        (json!({ "tool": "flat3" }), "tool"),
    ] {
        let e = errors(|j| merge(plug(j), &edit));
        // An end mill is also no cutter a V-carving takes (`unsupported` at the same place).
        let want: Vec<_> = if at == "tool" {
            vec![
                ("unsupported", format!("{op}/tool")),
                ("invalid_value", format!("{op}/tool")),
            ]
        } else {
            one("invalid_value", format!("{op}/{at}"))
        };
        assert_eq!(e, want, "{edit}");
    }
}

#[test]
fn a_clearing_pocket_serves_a_later_flat_bottom_carving_of_its_setup() {
    let clears = format!("{POCKET}/0/kind/pocket/clears");
    let set = |id: &'static str| {
        move |j: &mut Value| {
            j["setups"][0]["operations"][0]["kind"]["pocket"]["clears"] = json!(id);
        }
    };
    assert_eq!(
        errors(set("nowhere")),
        one("unknown_reference", clears.clone())
    );
    // Another setup's carving.
    assert_eq!(errors(set("plug")), one("invalid_value", clears.clone()));
    // Itself: not after it, and no carving.
    assert_eq!(
        errors(set("pocket-clear")),
        one("invalid_value", clears.clone())
    );
    // A carving before it.
    let e = errors(|j| {
        let ops = j["setups"][0]["operations"].as_array_mut().unwrap();
        ops.swap(0, 1);
    });
    assert_eq!(
        e,
        one("invalid_value", format!("{POCKET}/1/kind/pocket/clears"))
    );
    // A carving with no floor.
    let e = errors(|j| {
        pocket(j)["kind"] = json!({ "vcarve": {} });
        pocket(j)["heights"] = json!({});
        plug(j)["kind"]["vcarve"]["inlay"]["of"] = json!("plug");
    });
    assert!(e.contains(&("invalid_value", clears.clone())), "{e:?}");
    // A pocket clearing a plug's floor: the plug is flat-bottom by its link.
    assert_eq!(errors(|_| {}), vec![]);
}

#[test]
fn what_a_clearing_pocket_derives_is_not_set_on_it() {
    let op = format!("{POCKET}/0");
    for (edit, at) in [
        (json!({ "geometry": { "part": "design" } }), "geometry/part"),
        (
            json!({ "geometry": { "select": { "regions": [0] } } }),
            "geometry/select",
        ),
        (json!({ "heights": { "bottom": 17 } }), "heights/bottom"),
        (
            json!({ "heights": { "allowance_xy": 1.7 } }),
            "heights/allowance_xy",
        ),
    ] {
        let e = errors(|j| merge(&mut j["setups"][0]["operations"][0], &edit));
        assert_eq!(e, one("invalid_value", format!("{op}/{at}")), "{edit}");
    }
    // Its own values stay its own: stepover, rest, the step-down.
    let e = errors(|j| {
        merge(
            &mut j["setups"][0]["operations"][0],
            &json!({ "kind": { "pocket": { "stepover": 0.3, "rest": true } }, "heights": { "step_down": 1 } }),
        );
        j["setups"][0]["operations"].as_array_mut().unwrap().insert(
            0,
            json!({
                "id": "face", "tool": "flat3", "kind": { "facing": {} }, "feeds": feeds(),
                "heights": { "bottom": 19.5 }
            }),
        );
    });
    assert_eq!(e, vec![]);
}

/// Merges `patch` into `v` object by object.
fn merge(v: &mut Value, patch: &Value) {
    match (v, patch) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, pv) in b {
                merge(a.entry(k.clone()).or_insert(Value::Null), pv);
            }
        }
        (slot, p) => *slot = p.clone(),
    }
}

/// A rename of the carving takes its links along (M2n.5): the pocket that clears its floor and
/// its plug name it, `references` lists both fields as they are in the file, and the job stays
/// valid. A rename of the plug takes its own clearing pocket along. Renaming back gives the job
/// again.
#[test]
fn renaming_a_carving_renames_its_clearing_pocket_and_its_plug() {
    let parsed = || Job::from_json(&pair().to_string(), &library()).unwrap();
    let mut j = parsed();
    let refs = [
        format!("{POCKET}/0/kind/pocket/clears"),
        format!("{PLUG}/1/kind/vcarve/inlay/of"),
    ];
    assert_eq!(j.references(ItemKind::Operation, "pocket"), refs);
    assert_eq!(
        j.references(ItemKind::Operation, "plug"),
        [format!("{PLUG}/0/kind/pocket/clears")]
    );
    assert!(j.references(ItemKind::Operation, "pocket-clear").is_empty());
    let file: Value = serde_json::from_str(&j.to_json()).unwrap();
    for p in &refs {
        assert_eq!(file.pointer(p), Some(&json!("pocket")), "{p}");
    }
    let changed = j.rename(ItemKind::Operation, "pocket", "walls").unwrap();
    assert_eq!(changed.get(1..).unwrap(), refs.as_slice());
    assert_eq!(j.references(ItemKind::Operation, "walls"), refs);
    assert!(j.references(ItemKind::Operation, "pocket").is_empty());
    let file: Value = serde_json::from_str(&j.to_json()).unwrap();
    for p in &refs {
        assert_eq!(file.pointer(p), Some(&json!("walls")), "{p}");
    }
    assert_eq!(j.validate(&library()), vec![]);
    j.rename(ItemKind::Operation, "plug", "plug-2").unwrap();
    assert_eq!(j.validate(&library()), vec![]);
    j.rename(ItemKind::Operation, "plug-2", "plug").unwrap();
    j.rename(ItemKind::Operation, "walls", "pocket").unwrap();
    assert_eq!(j, parsed());
}
