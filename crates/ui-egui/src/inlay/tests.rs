//! The inlay action's checks and what it adds (M5.40), on a pocket board of the job format's
//! own example (`crates/job/tests/inlay.rs`): a clearing pocket and the flat-bottom carving.

use super::*;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use std::collections::BTreeMap;

fn feeds() -> Value {
    json!({ "rpm": 18000, "cut": 1200, "plunge": 300 })
}

/// One setup: the pocket board 100 × 60 × 20 with a clearing pocket and the carving, 3 mm deep,
/// on the design at `transform`.
fn job_with(transform: Option<Value>) -> Value {
    let source = json!({ "path": "design.dxf", "sha256": "0".repeat(64), "format": "dxf" });
    let mut part = json!({ "id": "design", "source": source });
    if let Some(t) = transform {
        part["transform"] = t;
    }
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
        "parts": [part],
        "setups": [{
            "id": "board",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 20] } },
                "material": { "wood": { "kind": "maple" } }
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [
                { "id": "clear", "tool": "flat3", "kind": { "pocket": { "clears": "pocket" } },
                  "feeds": feeds() },
                { "id": "pocket", "tool": "v60", "kind": { "vcarve": { "flat_bottom": true } },
                  "geometry": { "part": "design" }, "feeds": feeds(),
                  "heights": { "bottom": -3, "step_down": 1 } }
            ]
        }]
    })
}

fn job() -> Value {
    job_with(None)
}

const VALUES: Values = Values {
    glue_gap: 0.5,
    depth: 4.0,
    margin: 5.0,
};

/// `job` with `planned`'s patch applied.
fn applied(job: &Value, planned: &Planned) -> Value {
    let mut out = job.clone();
    for op in &planned.patch {
        let list = op["path"]
            .as_str()
            .unwrap()
            .trim_end_matches("/-")
            .trim_start_matches('/');
        out[list].as_array_mut().unwrap().push(op["value"].clone());
    }
    out
}

fn parses(job: &Value) -> Result<(), String> {
    let m = Machine::from_json(include_str!(
        "../../../../machines/generic-grbl-300x300.json"
    ))
    .unwrap();
    let library = BTreeMap::from([(m.id.clone(), m)]);
    Job::from_json(&job.to_string(), &library)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// The action adds the mirrored part, the plug's setup with a copy of the clearing pocket and
/// the plug, and the job reads as a valid inlay pair.
#[test]
fn the_plan_adds_the_part_the_setup_and_the_plug() {
    let j = job();
    let p = plan(&j, "pocket", &VALUES).unwrap();
    assert_eq!(
        (p.part.as_str(), p.setup.as_str(), p.plug.as_str(), p.at),
        ("design-mirrored", "board-plug", "pocket-plug", (1, 1))
    );
    let after = applied(&j, &p);
    parses(&after).unwrap();
    let part = &after["parts"][1];
    assert_eq!(part["source"], j["parts"][0]["source"]);
    assert_eq!(
        part["transform"],
        json!([
            [-1.0, 0.0, 0.0, 100.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ])
    );
    let setup = &after["setups"][1];
    assert_eq!(setup["stock"], j["setups"][0]["stock"]);
    assert_eq!(setup["wcs"], j["setups"][0]["wcs"]);
    let ops = setup["operations"].as_array().unwrap();
    assert_eq!(ops[0]["id"], "clear-plug");
    assert_eq!(ops[0]["kind"]["pocket"]["clears"], "pocket-plug");
    assert_eq!(
        ops[1],
        json!({
            "id": "pocket-plug", "tool": "v60",
            "kind": { "vcarve": { "inlay": {
                "of": "pocket", "glue_gap": 0.5, "depth": 4.0, "margin": 5.0 } } },
            "geometry": { "part": "design-mirrored" },
            "feeds": feeds(),
            "heights": { "step_down": 1 }
        })
    );
}

/// A rotated and moved pocket part keeps its placement on the plug, then is mirrored: a point
/// of the design lands at the mirror image, across the stock's middle, of where the pocket
/// has it.
#[test]
fn a_placed_part_is_mirrored_after_its_placement() {
    // A quarter turn about +Z, then 70 along x and 10 along y.
    let t = json!([[0, -1, 0, 70], [1, 0, 0, 10], [0, 0, 1, 0]]);
    let j = job_with(Some(t.clone()));
    let p = plan(&j, "pocket", &VALUES).unwrap();
    let after = applied(&j, &p);
    parses(&after).unwrap();
    let at = |rows: &Value, q: [f64; 3]| -> [f64; 3] {
        let r = |i: usize| {
            let row = &rows[i];
            let v = |k: usize| row[k].as_f64().unwrap();
            v(0) * q[0] + v(1) * q[1] + v(2) * q[2] + v(3)
        };
        [r(0), r(1), r(2)]
    };
    for q in [[0.0, 0.0, 0.0], [12.0, 5.0, 0.0], [3.0, -7.0, 2.0]] {
        let pocket = at(&t, q);
        let plug = at(&after["parts"][1]["transform"], q);
        assert_eq!(plug, [100.0 - pocket[0], pocket[1], pocket[2]], "{q:?}");
    }
}

/// Taken names get a number; a second plug of the same pocket is refused.
#[test]
fn ids_are_unique_and_a_pocket_has_one_plug() {
    let j = job();
    let after = applied(&j, &plan(&j, "pocket", &VALUES).unwrap());
    assert_eq!(
        can_be_pocket(&after, "pocket"),
        Err("This carving has a plug already: pocket-plug".to_owned())
    );
    assert!(
        can_be_pocket(&after, "pocket-plug")
            .unwrap_err()
            .contains("is a plug itself")
    );
    let mut j = job();
    let source = j["parts"][0]["source"].clone();
    j["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "design-mirrored", "source": source }));
    j["setups"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "board-plug", "operations": [] }));
    let p = plan(&j, "pocket", &VALUES).unwrap();
    assert_eq!(
        (p.part.as_str(), p.setup.as_str()),
        ("design-mirrored-2", "board-plug-2")
    );
}

/// Without a clearing pocket the plug comes alone; the job still reads (the engine says what
/// stands on the plug's floor).
#[test]
fn a_carving_without_a_clearing_pocket_gets_its_plug_alone() {
    let mut j = job();
    j["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let p = plan(&j, "pocket", &VALUES).unwrap();
    assert_eq!(p.at, (1, 0));
    parses(&applied(&j, &p)).unwrap();
}

/// What cannot be a pocket says why.
#[test]
fn a_carving_that_cannot_be_a_pocket_says_why() {
    let why = |edit: &dyn Fn(&mut Value)| {
        let mut j = job();
        edit(&mut j["setups"][0]["operations"][1]);
        can_be_pocket(&j, "pocket").unwrap_err()
    };
    assert!(why(&|o| o["kind"] = json!({ "pocket": {} })).contains("is a V-carving"));
    assert!(why(&|o| o["kind"]["vcarve"]["flat_bottom"] = json!(false)).contains("Flat bottom"));
    assert!(why(&|o| o["kind"]["vcarve"]["start_depth"] = json!(1)).contains("start depth"));
    assert!(why(&|o| o["enabled"] = json!(false)).contains("Switch the carving on"));
    let mut j = job();
    j["setups"][0]["stock"]["shape"] = json!({ "cylinder": { "d": 50, "length": 20 } });
    assert!(can_be_pocket(&j, "pocket").unwrap_err().contains("no box"));
    assert!(can_be_pocket(&job(), "clear").is_err());
}
