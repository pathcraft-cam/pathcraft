//! A V-carving with a start depth (M5.38) judged against the part `pathcraft-reference` derives
//! from its job: a program that carves the shape the job asks for passes with no gouge, the
//! same program judged as if the start depth were 0 is a gouge (the field is honoured), and a
//! defect just past the oracle's gouge tolerance is still reported at its line.
//!
//! The program is written here by hand from the geometry, not by the strategy: a 20 × 4 mm
//! rectangle carved with a 90° V-bit and a start depth of 1 mm. Its centre line lies 2 mm from
//! the long sides, so the tip runs there `1 + 2 / tan(45°)` = 3 mm deep, and up the four
//! bisectors to the corners, where it is 1 mm deep: the union of the bit's cones along these
//! lines is the carving, which above the start plane reaches up to 1 mm outside the outline.
//! The tool leaves each stroke straight up at feed (the oracle sweeps a rapid conservatively).

#[path = "../../../oracle/tests/common/mod.rs"]
mod common;

use common::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_job::Job;
use pathcraft_oracle::code;
use pathcraft_reference::PartView;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn job(start_depth: f64) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "plug" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "v90",
            "tool": {{
                "number": 1, "name": "90 degree V-bit", "cutter": {{ "kind": "vbit", "d": 12.7, "angle": 90, "tip_d": 0 }},
                "flute_length": 7, "shank_d": 6.35, "stickout": 25, "gauge_length": 65,
                "flutes": 2, "center_cutting": true
            }}
        }}],
        "parts": [{{
            "id": "drawing",
            "source": {{ "path": "drawing.dxf", "sha256": "{}", "format": "dxf" }}
        }}],
        "setups": [{{
            "id": "top",
            "stock": {{
                "shape": {{ "box": {{ "min": [0, 0, -10], "max": [40, 14, 0] }} }},
                "material": {{ "wood": {{ "kind": "maple" }} }}
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "carve", "tool": "v90", "kind": {{ "vcarve": {{ "start_depth": {start_depth} }} }},
                "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 200 }}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn drawing() -> Vec<Polyline> {
    let v = |x, y| Vertex::line(Vec2::new(x, y));
    vec![
        Polyline::new(
            vec![v(10.0, 5.0), v(30.0, 5.0), v(30.0, 9.0), v(10.0, 9.0)],
            true,
        )
        .unwrap(),
    ]
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: v(0.0, 0.0, -10.0),
        max: v(40.0, 14.0, 0.0),
    }
}

/// The verify input with the part derived from the job with `start_depth`.
fn input_for(start_depth: f64) -> pathcraft_oracle::VerifyInput {
    let curves = drawing();
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves.as_slice()),
            top: 0.0,
            solid: None,
        })
    };
    let j = job(start_depth);
    let cuts = pathcraft_reference::setup_cuts(&j, 0, &view).unwrap();
    let part = pathcraft_reference::derive::derived_part(stock(), &cuts).unwrap();
    let mut inp = input(part, stock().min, stock().max);
    inp.tools = BTreeMap::from([(1, j.tools[0].tool.clone())]);
    inp
}

/// The carving's moves, the centre line ending `extra` deeper than the job asks, and that
/// line.
fn program_lines(extra: f64) -> (Vec<String>, String) {
    let centre = format!("G1 X28 Y7 Z{}", f(-3.0 - extra));
    let body = vec![
        "G0 X10 Y5".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-1 F200".to_owned(),
        "G1 X12 Y7 Z-3 F600".to_owned(),
        centre.clone(),
        "G1 X30 Y5 Z-1".to_owned(),
        "G1 Z5 F600".to_owned(),
        "G0 X10 Y9".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-1 F200".to_owned(),
        "G1 X12 Y7 Z-3 F600".to_owned(),
        "G1 Z5 F600".to_owned(),
        "G0 X30 Y9".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-1 F200".to_owned(),
        "G1 X28 Y7 Z-3 F600".to_owned(),
        "G1 Z5 F600".to_owned(),
    ];
    (program(&body), centre)
}

#[test]
fn a_carving_with_a_start_depth_passes_against_its_derived_part() {
    let (lines, _) = program_lines(0.0);
    let r = pathcraft_oracle::verify(&text(&lines), &input_for(1.0));
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
}

#[test]
fn the_same_carving_judged_without_its_start_depth_is_a_gouge() {
    // Derived as if the walls met the outline at the top, the carving 1 mm deeper everywhere
    // and wider than the outline is a gouge: the reference reads the field.
    let (lines, _) = program_lines(0.0);
    let r = pathcraft_oracle::verify(&text(&lines), &input_for(0.0));
    assert!(!r.pass);
    assert!(r.count(code::GOUGE) > 0);
}

#[test]
fn a_centre_line_just_past_the_gouge_tolerance_is_reported_at_its_line() {
    // The centre line ending 0.02 mm deeper: there the 90° flanks stand 0.02·sin 45° ≈ 0.014 mm
    // into the walls, just past the oracle's 0.01 mm.
    let (lines, centre) = program_lines(0.02);
    let r = pathcraft_oracle::verify(&text(&lines), &input_for(1.0));
    assert!(!r.pass);
    let at = line_of(&lines, &centre);
    let first = r.with_code(code::GOUGE).map(|g| g.line).min();
    assert_eq!(first, Some(at), "{:?}", blocks(&r));
    // Within the tolerance (0.005 mm deeper) no gouge is reported.
    let (lines, _) = program_lines(0.005);
    let r = pathcraft_oracle::verify(&text(&lines), &input_for(1.0));
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
}
