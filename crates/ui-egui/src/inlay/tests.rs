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

/// The rest of what cannot be a pocket: a missing Bottom, a part placed by nesting, a missing
/// part, a tool axis other than +Z, a turned workpiece frame, rotary workholding (rule 7), and
/// an origin at a point of another part.
#[test]
fn a_pocket_off_the_plain_three_axis_case_says_why() {
    let why = |edit: &dyn Fn(&mut Value)| {
        let mut j = job();
        edit(&mut j);
        can_be_pocket(&j, "pocket").unwrap_err()
    };
    let op = "/setups/0/operations/1";
    let at = |j: &mut Value, p: &str| j.pointer_mut(&format!("{op}{p}")).unwrap().take();
    assert!(why(&|j| drop(at(j, "/heights/bottom"))).contains("Bottom"));
    assert!(
        why(&|j| j["setups"][0]["nesting"] = json!({ "instances": [
            { "part": "design", "at": [0, 0], "rotation": 0 } ] }))
        .contains("nested instances")
    );
    assert!(why(&|j| j["parts"][0]["id"] = json!("other")).contains("No part design"));
    assert!(
        why(&|j| j["setups"][0]["operations"][1]["tool_axis"] = json!({ "fixed": [1, 0, 0] }))
            .contains("tool axis is not +Z")
    );
    assert!(
        why(&|j| j["setups"][0]["operations"][1]["tool_axis"] =
            json!({ "indexed": { "joints": { "A": 90 } } }))
        .contains("tool axis is not +Z")
    );
    assert!(
        why(&|j| j["setups"][0]["wcs"]["orientation"] = json!([[0, -1, 0], [1, 0, 0], [0, 0, 1]]))
            .contains("turned")
    );
    assert!(
        why(&|j| j["setups"][0]["workholding"] = json!({ "rotary": { "joint": "A" } }))
            .contains("rotary axis")
    );
    assert!(
        why(&|j| j["setups"][0]["wcs"]["origin"] =
            json!({ "part_point": { "part": "fixture", "point": [1, 2, 3] } }))
        .contains("a point of the part fixture")
    );
    // The format's spellings of the plain case are fine: +Z and the identity, written out.
    let mut j = job();
    j["setups"][0]["operations"][1]["tool_axis"] = json!({ "fixed": [0, 0, 1] });
    j["setups"][0]["wcs"]["orientation"] = json!([[1, 0, 0], [0, 1, 0], [0, 0, 1]]);
    j["setups"][0]["workholding"] = json!("table");
    assert_eq!(can_be_pocket(&j, "pocket"), Ok(()));
}

/// An origin at a point of its own goes with the mirrored design: given coordinates are
/// mirrored, a point of the pocket's part becomes the mirrored part's, mirrored.
#[test]
fn an_origin_at_a_point_is_mirrored_with_the_part() {
    let origin_after = |origin: Value| {
        let mut j = job();
        j["setups"][0]["wcs"]["origin"] = origin;
        let p = plan(&j, "pocket", &VALUES).unwrap();
        let after = applied(&j, &p);
        parses(&after).unwrap();
        after["setups"][1]["wcs"]["origin"].clone()
    };
    assert_eq!(
        origin_after(json!({ "explicit": [30, 5, 20] })),
        json!({ "explicit": [70.0, 5, 20] })
    );
    assert_eq!(
        origin_after(json!({ "part_point": { "part": "design", "point": [10, 5, 20] } })),
        json!({ "part_point": { "part": "design-mirrored", "point": [90.0, 5, 20] } })
    );
    assert_eq!(
        origin_after(json!("stock_top_center")),
        json!("stock_top_center")
    );
}

/// New ids stay within the format's 64 characters, however long the pocket's.
#[test]
fn long_ids_stay_within_64_characters() {
    let mut j = job();
    let long = "p".repeat(64);
    j["setups"][0]["operations"][1]["id"] = json!(long);
    j["setups"][0]["operations"][0]["kind"]["pocket"]["clears"] = json!(long);
    j["setups"][0]["id"] = json!("b".repeat(64));
    j["parts"][0]["id"] = json!("d".repeat(64));
    j["setups"][0]["operations"][1]["geometry"]["part"] = json!("d".repeat(64));
    let p = plan(&j, &long, &VALUES).unwrap();
    for id in [&p.part, &p.setup, &p.plug] {
        assert!(id.chars().count() <= 64, "{id}");
    }
    parses(&applied(&j, &p)).unwrap();
}

/// The identities this module writes are the format's.
#[test]
fn the_identities_are_the_formats() {
    assert_eq!(IDENTITY, pathcraft_job::IDENTITY);
    assert_eq!(ROT_IDENTITY, pathcraft_job::ROT_IDENTITY);
}

/// The stock top read from the job alone is the job model's, for each kind of origin; the
/// pocket's floor depth is that less its Bottom.
#[test]
fn the_stock_top_is_the_job_models() {
    assert_eq!(floor_depth(&job(), "pocket"), Some(3.0));
    let m = Machine::from_json(include_str!(
        "../../../../machines/generic-grbl-300x300.json"
    ))
    .unwrap();
    let library = BTreeMap::from([(m.id.clone(), m)]);
    for origin in [
        json!({ "stock_corner": { "x": "min", "y": "min", "z": "top" } }),
        json!({ "stock_corner": { "x": "max", "y": "min", "z": "bottom" } }),
        json!("stock_top_center"),
        json!({ "explicit": [1, 2, 7.5] }),
        json!({ "part_point": { "part": "design", "point": [1, 2, -4] } }),
    ] {
        // The part moved up: a `part_point`'s point is in the job frame, so it does not move.
        let mut j = job_with(Some(json!([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 7]])));
        j["setups"][0]["wcs"]["origin"] = origin.clone();
        let model = Job::from_json(&j.to_string(), &library).unwrap();
        let expected = model.setups[0].stock_top_in_workpiece();
        assert!(expected.is_some(), "{origin}");
        assert_eq!(stock_top(&j["setups"][0]), expected, "{origin}");
    }
    let mut j = job_with(Some(json!([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 7]])));
    j["setups"][0]["wcs"]["origin"] =
        json!({ "part_point": { "part": "design", "point": [1, 2, -4] } });
    // Top 20 less the origin's -4, less the Bottom -3.
    assert_eq!(floor_depth(&j, "pocket"), Some(27.0));
}

/// Where the job alone does not give the pocket's floor depth, the pocket is refused with the
/// reason: the form, which works out the plug's start depth and bounds from it, does not open
/// and nothing can be sent.
#[test]
fn a_pocket_without_a_known_floor_depth_says_why() {
    let mut j = job();
    j["setups"][0]["stock"]["shape"]["box"]["max"][2] = json!("top");
    assert_eq!(floor_depth(&j, "pocket"), None);
    let why = can_be_pocket(&j, "pocket").unwrap_err();
    assert!(
        why.contains("floor depth does not follow from the job"),
        "{why}"
    );
    assert_eq!(plan(&j, "pocket", &VALUES).unwrap_err(), why);
}
