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
            solid: None,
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

/// A job on the drawing with a 60° V-bit `v` (tip `tip`) and a 3 mm end mill `e`, and the
/// operations `ops` (JSON).
fn carving_job(tip: f64, ops: &str) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "sign" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "v",
            "tool": {{
                "number": 1, "name": "V-bit", "cutter": {{ "kind": "vbit", "d": 6, "angle": 60, "tip_d": {tip} }},
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }}
        }}, {{
            "id": "e",
            "tool": {{
                "number": 2, "name": "3 mm flat", "cutter": {{ "kind": "flat", "d": 3 }},
                "flute_length": 20, "shank_d": 3, "stickout": 30, "gauge_length": 70,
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
            "operations": {ops}
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn op(id: &str, tool: &str, kind: &str, heights: &str, select: &str) -> String {
    format!(
        r#"{{ "id": "{id}", "tool": "{tool}", "kind": {kind},
             "geometry": {{ "select": {select} }},
             "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 200 }}, "heights": {heights} }}"#
    )
}

#[test]
fn a_vcarve_is_read_as_a_carving_of_its_regions() {
    let ops = format!(
        "[{}]",
        op(
            "carve",
            "v",
            r#"{ "vcarve": {} }"#,
            r#"{ "bottom": -2 }"#,
            r#""all""#
        )
    );
    let c = cuts(&carving_job(0.0, &ops), &drawing()).unwrap();
    let [
        Cut {
            removal: Removal::Carve(k),
            bottom,
            ..
        },
    ] = c.as_slice()
    else {
        panic!("{c:?}");
    };
    // 60°: √3 mm deep per mm from the outline; the cone 3·√3 mm high, below the flutes.
    assert!((k.depth_per_mm - 3f64.sqrt()).abs() < 1e-12);
    assert!((k.cutting_depth - 3.0 * 3f64.sqrt()).abs() < 1e-12);
    assert_eq!(
        (k.bottom, *bottom, k.flat_bottom, k.start_depth),
        (Some(-2.0), -2.0, false, 0.0)
    );
    assert_eq!(k.rings.len(), 2);
}

#[test]
fn a_flat_tipped_bit_and_a_flat_bottom_without_a_floor_are_errors() {
    let ops = format!(
        "[{}]",
        op("carve", "v", r#"{ "vcarve": {} }"#, "{}", r#""all""#)
    );
    let e = cuts(&carving_job(0.2, &ops), &drawing()).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/operations/0/tool")
    );
    let mut j = carving_job(0.0, &ops);
    if let OpKind::Vcarve(v) = &mut j.setups[0].operations[0].kind {
        v.flat_bottom = true;
    }
    let e = cuts(&j, &drawing()).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_JOB, "/setups/0/operations/0/heights/bottom")
    );
}

#[test]
fn a_pocket_on_the_carvings_curves_keeps_its_allowance() {
    let pocket = |select: &str| {
        op(
            "clear",
            "e",
            r#"{ "pocket": {} }"#,
            r#"{ "bottom": -2, "allowance_xy": 1.1547 }"#,
            select,
        )
    };
    let carve = op(
        "carve",
        "v",
        r#"{ "vcarve": { "flat_bottom": true } }"#,
        r#"{ "bottom": -2 }"#,
        r#""all""#,
    );
    // On the same curves: the regions at least the allowance from the outline.
    let c = cuts(
        &carving_job(0.0, &format!("[{}, {carve}]", pocket(r#""all""#))),
        &drawing(),
    )
    .unwrap();
    assert!(
        matches!(&c[0].removal, Removal::Inset { allowance, .. } if *allowance == 1.1547),
        "{c:?}"
    );
    // On other curves the allowance leaves stock for a later operation, as before.
    let c = cuts(
        &carving_job(
            0.0,
            &format!("[{}, {carve}]", pocket(r#"{ "curves": [0] }"#)),
        ),
        &drawing(),
    )
    .unwrap();
    assert!(matches!(&c[0].removal, Removal::Inside(_)), "{c:?}");
}

#[test]
fn the_start_depth_is_read_from_the_job() {
    let read = |kind: &str| {
        let ops = format!("[{}]", op("carve", "v", kind, "{}", r#""all""#));
        let c = cuts(&carving_job(0.0, &ops), &drawing()).unwrap();
        match &c[0].removal {
            Removal::Carve(k) => k.start_depth,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(read(r#"{ "vcarve": {} }"#), 0.0);
    assert_eq!(read(r#"{ "vcarve": { "start_depth": 0.75 } }"#), 0.75);
}
