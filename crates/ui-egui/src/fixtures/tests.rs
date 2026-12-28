//! M2l.6: the setup's fixtures are listed, added, edited and removed in its editor, written in
//! the job format's `fixtures`, drawn in the 3D view and judged by the verifier.

use super::*;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::open;
use crate::bottom_tests::ui;
use crate::editors::APPLY_PROPERTIES;
use crate::harness::Script;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

fn edits(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "job.edit")
        .count()
}

fn fixtures(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap()["setups"][0]["fixtures"].clone()
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn value(h: &Harness<'_, Shell>, label: &str) -> Option<String> {
    h.get_by_label(label).value()
}

fn drawn(h: &Harness<'_, Shell>) -> Vec<(String, Bounds)> {
    h.state()
        .view
        .fixtures()
        .iter()
        .map(|n| (n.label.clone(), n.bounds))
        .collect()
}

/// A clamp added in the setup's editor: drawn while it is edited, written as the job format's
/// box from its position and size in one `job.edit` (the job states the default frame), and
/// judged by the verifier, which blocks a facing pass that runs into it. The position is in the
/// job frame; the view draws it in the workpiece frame, here 21 mm lower (the work origin on the
/// stock's top). Removed again, it leaves the job's `fixtures` out.
#[test]
fn a_fixture_is_added_drawn_verified_and_removed() {
    let files = block_files();
    let mut h = ui(&files);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Properties of top");
    assert!(drawn(&h).is_empty());
    let sent = edits(&h);
    click(&mut h, "Add fixture");
    type_into(&mut h, "Fixture name", "clamp");
    for (axis, at, size) in [("x", "102", "10"), ("y", "20", "20"), ("z", "0", "25")] {
        type_into(&mut h, &format!("Fixture position (mm) {axis}"), at);
        type_into(&mut h, &format!("Fixture size (mm) {axis}"), size);
    }
    // Drawn as the fields give it, before it is applied, in the workpiece frame.
    let clamp = Bounds {
        min: [102.0, 20.0, -21.0],
        max: [112.0, 40.0, 4.0],
    };
    assert_eq!(drawn(&h), vec![("clamp".to_owned(), clamp)]);
    assert_eq!(fixtures(&h), Value::Null);
    click(&mut h, APPLY_PROPERTIES);
    assert_eq!(edits(&h), sent + 1, "{:?}", h.state().problem_lines());
    assert_eq!(
        fixtures(&h),
        json!([{ "name": "clamp", "frame": "workpiece", "shape": { "box": { "min": [102.0, 20.0, 0.0], "max": [112.0, 40.0, 25.0] } } }])
    );
    // The job's fixture, drawn once no editor is open.
    click(&mut h, "Job");
    assert_eq!(drawn(&h), vec![("clamp".to_owned(), clamp)]);
    // The verifier judges it: the facing pass runs into the clamp.
    click(&mut h, "Calculate all");
    let lock = h.state().export_lock().unwrap();
    assert!(lock.starts_with("the program failed with "), "{lock}");
    // Removed: the job has no fixtures, and none is drawn.
    click(&mut h, "Properties of top");
    click(&mut h, "Remove fixture 1");
    assert!(drawn(&h).is_empty());
    click(&mut h, APPLY_PROPERTIES);
    assert_eq!(edits(&h), sent + 2, "{:?}", h.state().problem_lines());
    assert_eq!(fixtures(&h), Value::Null);
}

/// A fixture from the file shows its name, position and size, and keeps its numbers exactly
/// while they are left alone. A size of 0 is the size's error and nothing is sent. A
/// machine-frame fixture is listed but not drawn.
#[test]
fn a_fixture_from_the_file_is_edited_in_place() {
    let files = block_files();
    let mut h = ui(&files);
    let mut job = block_job(100.0, false);
    job["setups"][0]["fixtures"] = json!([
        { "name": "jaw", "shape": { "box": { "min": [-12.5, 0.1, -21], "max": [-2.5, 60.3, 4] } } }
    ]);
    open(&mut h, job);
    click(&mut h, "Properties of top");
    assert_eq!(value(&h, "Fixture name").as_deref(), Some("jaw"));
    assert_eq!(
        value(&h, "Fixture position (mm) x").as_deref(),
        Some("-12.5")
    );
    assert_eq!(value(&h, "Fixture size (mm) y").as_deref(), Some("60.2"));
    let jaw = Bounds {
        min: [-12.5, 0.1, -42.0],
        max: [-2.5, 60.3, -17.0],
    };
    assert_eq!(drawn(&h), vec![("jaw".to_owned(), jaw)]);
    let before = fixtures(&h);
    // Another field changed: the fixture is sent as it was, number for number.
    let sent = edits(&h);
    Script::new(&mut h).choose("Material", "Circuit board (PCB)");
    click(&mut h, APPLY_PROPERTIES);
    assert_eq!(edits(&h), sent + 1, "{:?}", h.state().problem_lines());
    assert_eq!(fixtures(&h), before);
    // A size of 0: the size's error, nothing sent.
    type_into(&mut h, "Fixture size (mm) z", "0");
    click(&mut h, APPLY_PROPERTIES);
    assert_eq!(edits(&h), sent + 1);
    let errors = &h.state().ws.forms["setup:top"].errors;
    assert_eq!(
        errors
            .get("/fixtures/0/shape/box/size/2")
            .map(String::as_str),
        Some("above 0"),
        "{errors:?}"
    );
    // A machine-frame fixture: listed with the others, not drawn.
    click(&mut h, "Job");
    let stop = json!({ "name": "stop", "frame": "machine",
                       "shape": { "box": { "min": [0, 0, 0], "max": [5, 5, 5] } } });
    let p = json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures/-", "value": stop }] });
    assert!(h.state_mut().edit("job.edit", p).is_some());
    h.run();
    click(&mut h, "Properties of top");
    let names: Vec<String> = h
        .query_all_by_label("Fixture name")
        .filter_map(|n| n.value())
        .collect();
    assert_eq!(names, ["jaw", "stop"]);
    assert_eq!(drawn(&h), vec![("jaw".to_owned(), jaw)]);
}

/// Only workpiece-frame fixtures whose box reads are drawn; the box's corners in either order.
#[test]
fn boxes_are_the_workpiece_fixtures_that_read() {
    let setup = json!({ "fixtures": [
        { "name": "a", "shape": { "box": { "min": [5, 0, 0], "max": [0, 5, 5] } } },
        { "name": "b", "frame": "workpiece", "shape": { "box": { "min": [0, 0, 0], "max": [1, 1, 1] } } },
        { "name": "c", "frame": "machine", "shape": { "box": { "min": [0, 0, 0], "max": [1, 1, 1] } } },
        { "name": "d", "shape": { "box": { "min": [0, 0], "max": [1, 1, 1] } } }
    ] });
    let b = boxes(&setup, [0.0; 3]);
    let names: Vec<&str> = b.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(b[0].bounds.min, [0.0, 0.0, 0.0]);
    assert_eq!(b[0].bounds.max, [5.0, 5.0, 5.0]);
    assert!(boxes(&json!({}), [0.0; 3]).is_empty());
    // Moved by the work origin: the job frame's zero lies at `origin` in the scene.
    let moved = boxes(&setup, [1.0, 2.0, 3.0]);
    assert_eq!(moved[1].bounds.min, [-1.0, -2.0, -3.0]);
    assert_eq!(moved[1].bounds.max, [0.0, -1.0, -2.0]);
}

/// A work origin off the stock's corner in X, Y and Z (the stock's top back right corner): a
/// clamp given in the job frame is drawn where the engine and the oracle place it, as far from
/// the stock the scene draws as it is from the stock box in the job.
#[test]
fn a_fixture_is_drawn_where_the_work_origin_puts_it() {
    let files = block_files();
    let mut h = ui(&files);
    let mut job = block_job(100.0, false);
    job["setups"][0]["wcs"]["origin"] =
        json!({ "stock_corner": { "x": "max", "y": "max", "z": "top" } });
    job["setups"][0]["fixtures"] = json!([
        { "name": "clamp", "shape": { "box": { "min": [102, 20, 0], "max": [112, 40, 25] } } }
    ]);
    open(&mut h, job);
    let stock = match h.state().view.state() {
        crate::view3d::ViewState::Ready(l) => l.stock.expect("the stock"),
        _ => panic!("the scene"),
    };
    // The stock box [0, 0, 0]..[100, 60, 21] with its top back right corner at the origin.
    assert_eq!(stock.min, [-100.0, -60.0, -21.0]);
    assert_eq!(
        drawn(&h),
        vec![(
            "clamp".to_owned(),
            Bounds {
                min: [2.0, -40.0, -21.0],
                max: [12.0, -20.0, 4.0],
            }
        )]
    );
}
