use super::*;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");

/// A STEP part (its file's sha256 all `a`) with the operations `ops` (JSON objects without
/// tool, feeds and heights, which are added).
fn job(ops: &[&str]) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let ops: Vec<String> = ops
        .iter()
        .enumerate()
        .map(|(i, o)| {
            format!(
                r#"{{ "id": "op-{i}", "tool": "ball", {o},
                "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 150 }}, "heights": {{}} }}"#
            )
        })
        .collect();
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "block" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{ "id": "ball", "tool": {{
            "number": 1, "name": "ball", "cutter": {{ "kind": "ball", "d": 6 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }}],
        "parts": [{{ "id": "block",
            "source": {{ "path": "block.step", "sha256": "{a}", "format": "step" }} }}],
        "setups": [{{
            "id": "top",
            "stock": {{ "shape": {{ "box": {{ "min": [0, 0, 0], "max": [100, 60, 21] }} }},
                "material": "aluminium" }},
            "wcs": {{ "register": "G54",
                "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{ops}]
        }}]
    }}"#,
        a = "a".repeat(64),
        ops = ops.join(",")
    );
    Job::from_json(&text, &machines).unwrap()
}

fn faces(list: &str) -> String {
    format!(
        r#""kind": {{ "waterline": {{}} }},
        "geometry": {{ "select": {{ "faces": {list} }}, "faces_sha256": "{}" }}"#,
        "a".repeat(64)
    )
}

const ALL: &str = r#""kind": { "dropcutter": { "stepover": 1 } }"#;

/// Faces of 2, 0, 3 and 1 triangles: face 0 is triangles 0–1, face 2 is 2–4, face 3 is 5.
const RUNS: [usize; 4] = [2, 0, 3, 1];

fn mask(on: &[usize]) -> Vec<bool> {
    (0..6).map(|t| on.contains(&t)).collect()
}

#[test]
fn the_target_is_the_union_of_the_selected_faces() {
    let j = job(&[&faces("[2]"), &faces("[3, 0]")]);
    let m = target_triangles(&j, 0, "block", &RUNS, 6).unwrap();
    assert_eq!(m, Some(mask(&[0, 1, 2, 3, 4, 5])));
    let j = job(&[&faces("[3]")]);
    assert_eq!(
        target_triangles(&j, 0, "block", &RUNS, 6).unwrap(),
        Some(mask(&[5]))
    );
}

/// An operation on the whole part makes it the target; a disabled one counts for nothing.
#[test]
fn an_operation_on_the_whole_part_makes_it_the_target() {
    let j = job(&[&faces("[3]"), ALL]);
    assert_eq!(target_triangles(&j, 0, "block", &RUNS, 6).unwrap(), None);
    let disabled = format!(r#"{ALL}, "enabled": false"#);
    let j = job(&[&faces("[3]"), &disabled]);
    assert_eq!(
        target_triangles(&j, 0, "block", &RUNS, 6).unwrap(),
        Some(mask(&[5]))
    );
    let j = job(&[ALL]);
    assert_eq!(target_triangles(&j, 0, "block", &RUNS, 6).unwrap(), None);
}

/// What does not fit is an error at the selection, never clamped.
#[test]
fn what_does_not_fit_is_an_error() {
    let j = job(&[&faces("[4]")]);
    let e = target_triangles(&j, 0, "block", &RUNS, 6).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/select/faces/0"
        )
    );
    // Only the empty face selected: no triangle to judge.
    let j = job(&[&faces("[1]")]);
    let e = target_triangles(&j, 0, "block", &RUNS, 6).unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    // Runs that do not cover the mesh, either way.
    let j = job(&[&faces("[0]")]);
    for (runs, n) in [(&RUNS[..], 7), (&RUNS[..], 5), (&[usize::MAX, 1][..], 6)] {
        let e = target_triangles(&j, 0, "block", runs, n).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{runs:?} {n}");
    }
    // A selection counted in another file.
    let mut j = job(&[&faces("[0]")]);
    j.setups[0].operations[0].geometry.faces_sha256 = Some("b".repeat(64));
    let e = target_triangles(&j, 0, "block", &RUNS, 6).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::INVALID_JOB,
            "/setups/0/operations/0/geometry/faces_sha256"
        )
    );
    // No such setup or part.
    let j = job(&[&faces("[0]")]);
    assert_eq!(
        target_triangles(&j, 1, "block", &RUNS, 6).unwrap_err().code,
        code::INVALID_VALUE
    );
    assert_eq!(
        target_triangles(&j, 0, "other", &RUNS, 6).unwrap_err().code,
        code::UNKNOWN_REFERENCE
    );
}
