//! A profile's isolation passes in the job format (M5.9): they round-trip, take a V-bit or an
//! engraver besides a flat end mill, and what they cannot have (a pass count or overlap out of
//! range, an inside or on side, tabs, a cone's lead-out) is refused at its field.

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
                "flute_length": 3, "shank_d": 3.175, "stickout": 20, "gauge_length": 50,
                "flutes": 1, "center_cutting": true
            }
        })
    };
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "board" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [
            tool("vbit", 1, json!({ "kind": "vbit", "d": 3.175, "angle": 30, "tip_d": 0.1 })),
            tool("ball", 2, json!({ "kind": "ball", "d": 1 })),
            tool("flat", 3, json!({ "kind": "flat", "d": 0.8 })),
        ],
        "parts": [
            { "id": "copper", "source": { "path": "copper.svg", "sha256": "0".repeat(64), "format": "svg" } },
            { "id": "model", "source": { "path": "board.stl", "sha256": "0".repeat(64), "format": "stl" } },
        ],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [60, 40, 1.6] } },
                "material": "pcb"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "verify_part": "model",
            "operations": [{
                "id": "isolate",
                "tool": "vbit",
                "kind": { "profile": { "isolation": { "passes": 2, "overlap": 0.4 } } },
                "geometry": { "part": "copper" },
                "feeds": { "rpm": 20000, "cut": 300, "plunge": 100 },
                "heights": { "bottom": -0.1 }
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

const AT: &str = "/setups/0/operations/0";

#[test]
fn isolation_round_trips_with_a_vbit() {
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    let OpKind::Profile(p) = &j.setups[0].operations[0].kind else {
        panic!("not a profile");
    };
    assert_eq!(
        p.isolation,
        Some(Isolation {
            passes: 2,
            overlap: 0.4
        })
    );
    let again = Job::from_json(&j.to_json(), &machines()).unwrap();
    assert_eq!(again, j);
    // The overlap defaults to 0; a profile without isolation writes none.
    let mut v = job();
    v["setups"][0]["operations"][0]["kind"] =
        json!({ "profile": { "isolation": { "passes": 1 } } });
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    let OpKind::Profile(p) = &j.setups[0].operations[0].kind else {
        panic!("not a profile");
    };
    assert_eq!(p.isolation.map(|i| i.overlap), Some(0.0));
    assert!(
        !serde_json::to_string(&Profile::default())
            .unwrap()
            .contains("isolation")
    );
}

#[test]
fn wrong_isolation_fields_are_refused_at_them() {
    let iso = format!("{AT}/kind/profile/isolation");
    for (passes, field) in [(0, "passes"), (17, "passes")] {
        assert_eq!(
            errors(|op| op["kind"]["profile"]["isolation"]["passes"] = json!(passes)),
            [("invalid_value", format!("{iso}/{field}"))]
        );
    }
    for overlap in [1.0, -0.1] {
        assert_eq!(
            errors(|op| op["kind"]["profile"]["isolation"]["overlap"] = json!(overlap)),
            [("invalid_value", format!("{iso}/overlap"))]
        );
    }
    for side in ["inside", "on"] {
        assert_eq!(
            errors(|op| op["kind"]["profile"]["side"] = json!(side)),
            [("invalid_value", iso.clone())]
        );
    }
    assert_eq!(
        errors(|op| {
            op["kind"]["profile"]["tabs"] = json!({ "count": 2, "width": 3, "height": 0.5 })
        }),
        [("invalid_value", format!("{AT}/kind/profile/tabs"))]
    );
    // A cone cuts into the stock top (the lead's review, B2).
    assert_eq!(
        errors(|op| op["heights"]["top"] = json!(-0.05)),
        [("unsupported", format!("{AT}/heights/top"))]
    );
    assert_eq!(
        errors(|op| op["linking"] = json!({ "lead_out": { "line": { "length": 1 } } })),
        [("unsupported", format!("{AT}/linking/lead_out"))]
    );
}

/// The job with setup edit `setup` and operation edit `op` applied.
fn setup_errors(
    setup: impl Fn(&mut Value),
    op: impl Fn(&mut Value),
) -> Vec<(&'static str, String)> {
    let mut v = job();
    setup(&mut v["setups"][0]);
    op(&mut v["setups"][0]["operations"][0]);
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

#[test]
fn a_cone_isolation_takes_a_top_only_where_it_is_the_stock_top() {
    let top = |t: f64| move |op: &mut Value| op["heights"]["top"] = json!(t);
    let keep = |_: &mut Value| {};
    // Origin on the stock top: the stock top is 0, as the strategy takes it.
    assert_eq!(setup_errors(keep, top(0.0)), []);
    // Origin on the stock bottom: the stock top is the board's thickness.
    let bottom = |s: &mut Value| s["wcs"]["origin"]["stock_corner"]["z"] = json!("bottom");
    assert_eq!(setup_errors(bottom, top(1.6)), []);
    assert_eq!(
        setup_errors(bottom, top(0.0)),
        [("unsupported", format!("{AT}/heights/top"))]
    );
    // An explicit origin 0.5 above the stock bottom.
    let explicit = |s: &mut Value| s["wcs"]["origin"] = json!({ "explicit": [0, 0, 0.5] });
    assert_eq!(
        setup_errors(explicit, |op| op["heights"]["top"] = json!(1.1)),
        []
    );
    // A stock from a part: its top is not known from the job alone, so any top is refused.
    let from_part = |s: &mut Value| {
        s["stock"]["shape"] = json!({ "from_part": { "part": "model", "offset": 0 } });
    };
    assert_eq!(setup_errors(from_part, keep), []);
    assert_eq!(
        setup_errors(from_part, top(0.0)),
        [("unsupported", format!("{AT}/heights/top"))]
    );
    // A flat end mill takes any top: its width does not change with depth.
    let flat = |op: &mut Value| {
        op["tool"] = json!("flat");
        op["heights"]["top"] = json!(-0.05);
    };
    assert_eq!(setup_errors(keep, flat), []);
}

#[test]
fn isolation_takes_flat_vbit_and_engraver_and_nothing_else() {
    let iso = OpKind::Profile(Profile {
        isolation: Some(Isolation {
            passes: 1,
            overlap: 0.0,
        }),
        ..Profile::default()
    });
    let plain = OpKind::Profile(Profile::default());
    let flat = pathcraft_tool::Cutter::Flat { d: 1.0 };
    let vbit = pathcraft_tool::Cutter::Vbit {
        d: 3.0,
        angle: 30.0,
        tip_d: 0.1,
    };
    let ball = pathcraft_tool::Cutter::Ball { d: 1.0 };
    assert!(iso.takes_cutter(&flat) && iso.takes_cutter(&vbit) && !iso.takes_cutter(&ball));
    assert!(plain.takes_cutter(&flat) && !plain.takes_cutter(&vbit));
    assert_eq!(
        errors(|op| op["tool"] = json!("ball")),
        [("unsupported", format!("{AT}/tool"))]
    );
}
