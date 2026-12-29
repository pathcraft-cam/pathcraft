//! M2m.1: importing a second part keeps the operations valid. In a job of one part, the
//! operations that name no part work on that part; once a second part joins they would have
//! to name one, so the import names the first part in them, in the same `job.edit` (one undo
//! step), and the Messages tab says which operations took it.

use crate::Shell;
use crate::bottom_tests::Files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::open;
use crate::bottom_tests::ui;
use crate::harness::Script;
use egui_kittest::Harness;
const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
use serde_json::Value;
use serde_json::json;

const BLOCK: &str = crate::abs!("/w/part.stl");
const SECOND: &str = crate::abs!("/w/second.stl");
const THIRD: &str = crate::abs!("/w/third.stl");

fn files() -> Files {
    Files::with(&[(BLOCK, BLOCK_STL), (SECOND, BLOCK_STL), (THIRD, BLOCK_STL)])
}

/// The block job with a raster finish beside its facing pass: neither names a part.
fn job() -> Value {
    let mut job = block_job(100.0, false);
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "finish", "tool": "flat6", "kind": { "dropcutter": { "stepover": 1 } },
            "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
        }));
    job
}

fn ops(h: &Harness<'_, Shell>) -> Vec<Value> {
    h.state().job().unwrap()["setups"][0]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["geometry"]["part"].clone())
        .collect()
}

fn edits(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "job.edit")
        .count()
}

fn messages(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state()
        .messages()
        .current()
        .iter()
        .map(|m| format!("{}: {}", m.code, m.text))
        .collect()
}

/// A second part: one `job.edit` adds it and names the block in both operations, the message
/// names them, and one Undo takes both back. A third part changes no operation.
#[test]
fn a_second_part_names_the_first_in_the_operations() {
    let files = files();
    let mut h = ui(&files);
    open(&mut h, job());
    assert_eq!(ops(&h), [Value::Null, Value::Null]);
    let sent = edits(&h);
    click(&mut h, "Geometry");
    Script::new(&mut h).pick_file("Import part…", SECOND);
    assert_eq!(edits(&h), sent + 1, "{:?}", h.state().problem_lines());
    let parts = h.state().job().unwrap()["parts"].as_array().unwrap().len();
    assert_eq!(parts, 2, "{:?}", h.state().problem_lines());
    assert_eq!(ops(&h), [json!("block"), json!("block")]);
    let messages = messages(&h);
    assert!(
        messages.contains(
            &"ops_name_part: Operations op-1, finish now name part block, which they worked on \
              as the job's only part"
                .to_owned()
        ),
        "{messages:?}"
    );
    // A third part: the operations name theirs already.
    Script::new(&mut h).pick_file("Import part…", THIRD);
    assert_eq!(edits(&h), sent + 2, "{:?}", h.state().problem_lines());
    assert_eq!(ops(&h), [json!("block"), json!("block")]);
    // One Undo takes the third part back, the next the second and the names together.
    click(&mut h, "Job");
    click(&mut h, "Undo");
    click(&mut h, "Undo");
    let parts = h.state().job().unwrap()["parts"].as_array().unwrap().len();
    assert_eq!(parts, 1);
    assert_eq!(ops(&h), [Value::Null, Value::Null]);
}

/// Operations that read no part are left alone: engraved text and a pocket that clears a
/// V-carving; an operation with a geometry object gets the part in it.
#[test]
fn only_operations_that_read_a_part_are_named() {
    let job = json!({ "setups": [
        { "operations": [
            { "id": "a" },
            { "id": "b", "geometry": { "select": "all" } },
            { "id": "c", "geometry": { "part": "x" } },
            { "id": "d", "geometry": { "text": { "text": "A" } } },
            { "id": "e", "kind": { "pocket": { "clears": "v" } } }
        ] },
        { "operations": [{ "id": "f", "kind": { "facing": {} } }] }
    ] });
    let (patch, named) = crate::ribbon::name_the_only_part(&job, "block");
    assert_eq!(named, ["a", "b", "f"]);
    assert_eq!(
        patch,
        [
            json!({ "op": "add", "path": "/setups/0/operations/0/geometry", "value": { "part": "block" } }),
            json!({ "op": "add", "path": "/setups/0/operations/1/geometry/part", "value": "block" }),
            json!({ "op": "add", "path": "/setups/1/operations/0/geometry", "value": { "part": "block" } }),
        ]
    );
}
