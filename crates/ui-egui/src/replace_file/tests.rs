//! *Replace file…* through the headless harness (M2n.3): a moved file re-linked keeps
//! everything; a revised file that lacks a picked face warns, naming the face; one undo step
//! each; the part's context menu offers the same button.

use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::replace_file::REPLACE_FILE;
use pathcraft_engine::sha256;
use serde_json::Value;
use serde_json::json;

const JOB: &str = crate::abs!("/w/job.json");
const BLOCK: &str = crate::abs!("/w/block.step");
const MOVED: &str = crate::abs!("/w/moved/block.step");
const WIDE: &str = crate::abs!("/w/wide.step");

/// A STEP box (faces: 0 bottom, 1 top, 2 front −Y, 3 back +Y, 4 left −X, 5 right +X).
fn step_box(size: [f64; 3]) -> Vec<u8> {
    pathcraft_import::step::box_file(size, false).into_bytes()
}

/// The corpus block job, its part the STEP box at `BLOCK`, with a
/// waterline `finish` on the box's front and top faces.
fn job(part: &[u8]) -> Value {
    let mut v: Value =
        serde_json::from_slice(include_bytes!("../../../../corpus/01-block/job.json")).unwrap();
    let hash = sha256::hex(part);
    v["parts"][0]["source"] = json!({ "path": BLOCK, "sha256": hash, "format": "step" });
    v["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 6 });
    v["setups"][0]["operations"] = json!([{
        "id": "finish", "tool": "flat6", "kind": { "waterline": {} },
        "geometry": { "select": { "faces": [2, 1] }, "faces_sha256": hash },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "step_down": 5 }
    }]);
    v
}

/// The job open with the part's inspector, the part's file gone from where the job says and
/// `files` there instead.
fn open(files: &[(&str, Vec<u8>)]) -> Harness<'static, Shell> {
    let old = step_box([100.0, 60.0, 20.0]);
    let mut host = MemHost::default();
    host.files
        .insert(JOB.into(), serde_json::to_vec(&job(&old)).unwrap());
    for (path, bytes) in files {
        host.files.insert((*path).into(), bytes.clone());
    }
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": JOB }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Part block");
    h
}

fn job_now(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap().clone()
}

fn replaces(h: &Harness<'_, Shell>) -> Vec<Value> {
    h.state()
        .log()
        .iter()
        .filter(|r| r.id == "part.replace")
        .map(|r| r.params.clone())
        .collect()
}

/// The file moved: the part reads it from its new place, and the operation, its picked faces
/// and the part's placement are what they were. One `part.replace`, one undo step.
#[test]
fn a_moved_file_relinked_keeps_everything() {
    let mut h = open(&[(MOVED, step_box([100.0, 60.0, 20.0]))]);
    let before = job_now(&h);
    let mut s = Script::new(&mut h);
    s.pick_file(REPLACE_FILE, MOVED);
    assert_eq!(
        replaces(s.h),
        vec![json!({ "part": "block", "path": MOVED })]
    );
    let mut expected = before.clone();
    expected["parts"][0]["source"]["path"] = json!(MOVED);
    assert_eq!(job_now(s.h), expected);
    assert_eq!(s.shell().problem_lines(), Vec::<String>::new());
    assert_eq!(s.shell().selection(), &Selection::Part("block".into()));
    s.click("Undo");
    assert_eq!(job_now(s.h), before);
}

/// A revised file, wider in Y: the front face is what it was and stays picked; the top is
/// another face now, so it leaves the selection with a warning that names it and its
/// operation. One undo step takes all of it back.
#[test]
fn a_revised_file_missing_a_picked_face_warns_naming_the_face() {
    let old = step_box([100.0, 60.0, 20.0]);
    let wide = step_box([100.0, 80.0, 20.0]);
    let mut h = open(&[(BLOCK, old), (WIDE, wide.clone())]);
    let before = job_now(&h);
    let mut s = Script::new(&mut h);
    s.pick_file(REPLACE_FILE, WIDE);
    let now = job_now(s.h);
    assert_eq!(
        now["parts"][0]["source"],
        json!({ "path": WIDE, "sha256": sha256::hex(&wide), "format": "step" })
    );
    assert_eq!(now["parts"][0]["transform"], before["parts"][0]["transform"]);
    let op = &now["setups"][0]["operations"][0];
    assert_eq!(op["geometry"]["select"], json!({ "faces": [2] }));
    assert_eq!(op["geometry"]["faces_sha256"], json!(sha256::hex(&wide)));
    assert_eq!(op["enabled"], json!(true));
    // (The wider part also sticks out of the block's stock, which the shell says by itself.)
    let lines: Vec<String> = s
        .shell()
        .problem_lines()
        .into_iter()
        .filter(|l| l.starts_with("face_lost"))
        .collect();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("operation finish"), "{lines:#?}");
    assert!(lines[0].contains("face 1"), "{lines:#?}");
    s.click("Undo");
    assert_eq!(job_now(s.h), before);
}

/// A file that does not read changes nothing and says why.
#[test]
fn a_file_that_does_not_read_changes_nothing() {
    let mut h = open(&[(WIDE, b"ISO-10303-21;".to_vec())]);
    let before = job_now(&h);
    let mut s = Script::new(&mut h);
    s.pick_file(REPLACE_FILE, WIDE);
    assert_eq!(job_now(s.h), before);
    assert_eq!(s.shell().problem_lines().len(), 1);
}

/// The part's context menu offers the inspector's button.
#[test]
fn the_parts_menu_offers_replace_file() {
    let h = open(&[]);
    let entries = h.state().menu_entries(&Selection::Part("block".into()));
    assert!(entries.iter().any(|e| e.label == REPLACE_FILE));
}
