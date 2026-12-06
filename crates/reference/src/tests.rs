use super::*;
use pathcraft_geom::Vertex;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// A job on a drawing with one operation of `kind` (JSON) and `heights` (JSON).
fn job(kind: &str, heights: &str) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "plate" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "flat6",
            "tool": {{
                "number": 1, "name": "6 mm flat", "cutter": {{ "kind": "flat", "d": 6 }},
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }}
        }}],
        "parts": [{{
            "id": "plate",
            "source": {{ "path": "plate.dxf", "sha256": "{}", "format": "dxf" }}
        }}],
        "setups": [{{
            "id": "top",
            "stock": {{
                "shape": {{ "box": {{ "min": [0, 0, 0], "max": [100, 60, 21] }} }},
                "material": "aluminium"
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "op-1",
                "tool": "flat6",
                "kind": {kind},
                "feeds": {{ "rpm": 18000, "cut": 1200, "plunge": 300 }},
                "heights": {heights}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    let v = |x, y| Vertex::line(Vec2::new(x, y));
    Polyline::new(vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)], true).unwrap()
}

/// A 40 x 20 outline with a 10 x 10 island.
fn drawing() -> Vec<Polyline> {
    vec![rect(10.0, 10.0, 50.0, 30.0), rect(20.0, 15.0, 30.0, 25.0)]
}

fn cuts(job: &Job, curves: &[Polyline]) -> Result<Vec<Cut>, Error> {
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves),
            top: 21.0,
        })
    };
    setup_cuts(job, 0, &view)
}

#[test]
fn adaptive_removes_what_a_pocket_removes() {
    let curves = drawing();
    let heights = r#"{ "bottom": 15 }"#;
    let pocket = cuts(&job(r#"{ "pocket": {} }"#, heights), &curves).unwrap();
    let adaptive = cuts(&job(r#"{ "adaptive": {} }"#, heights), &curves).unwrap();
    assert_eq!(adaptive, pocket);
    // The outline and the island, down to the bottom.
    let [
        Cut {
            removal: Removal::Inside(rings),
            bottom,
            ..
        },
    ] = adaptive.as_slice()
    else {
        panic!("{adaptive:?}");
    };
    assert_eq!(rings.len(), 2);
    assert_eq!(*bottom, 15.0);
}

#[test]
fn adaptive_parameters_and_allowances_do_not_change_the_part() {
    let curves = drawing();
    let plain = cuts(
        &job(r#"{ "adaptive": {} }"#, r#"{ "bottom": 15 }"#),
        &curves,
    )
    .unwrap();
    let tuned = cuts(
        &job(
            r#"{ "adaptive": {
                "target_engagement_deg": 40, "stepover": 0.1, "smoothing_radius": 1,
                "corner_radius": 0.5, "loop_radius": 1, "direction": "conventional",
                "feed_modulation": false
            } }"#,
            r#"{ "bottom": 15 }"#,
        ),
        &curves,
    )
    .unwrap();
    assert_eq!(tuned, plain);
    // An allowance leaves stock on the part; the part itself is the drawn one, as for a pocket.
    let heights = r#"{ "bottom": 15, "allowance_xy": 0.3, "allowance_z": 0.2 }"#;
    let pocket = cuts(&job(r#"{ "pocket": {} }"#, heights), &curves).unwrap();
    let adaptive = cuts(&job(r#"{ "adaptive": {} }"#, heights), &curves).unwrap();
    assert_eq!(adaptive, pocket);
    assert_eq!(adaptive, plain);
}

#[test]
fn adaptive_without_a_bottom_is_an_error_at_its_heights() {
    // The reference reads the job as it is, so it checks the bottom itself.
    let mut j = job(r#"{ "adaptive": {} }"#, r#"{ "bottom": 15 }"#);
    j.setups[0].operations[0].heights.bottom = None;
    let e = cuts(&j, &drawing()).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_JOB, "/setups/0/operations/0/heights/bottom")
    );
}

#[test]
fn a_disabled_adaptive_operation_removes_nothing() {
    let mut j = job(r#"{ "adaptive": {} }"#, r#"{ "bottom": 15 }"#);
    j.setups[0].operations[0].enabled = false;
    assert_eq!(cuts(&j, &drawing()).unwrap(), vec![]);
}
