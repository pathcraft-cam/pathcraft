//! M2h.11 through the headless harness: a waterline's *Select geometry* chooses faces of its
//! STEP part in the 3D view. A click on a face adds or removes it, the keyboard does the same,
//! *Done* puts the faces into the editor's form with the file they count in and *Apply* sends
//! one command; *All of the part* takes the file with it; a mesh part offers no faces and the
//! button says why.

use crate::Selection;
use crate::Shell;
use crate::geometry_mode::CANCEL;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::harness::solid_face_pos;
use crate::view3d::filter::PickKind;
use crate::view3d::pick::Picked;
use egui::Key;
use egui::Modifiers;
use pathcraft_engine::sha256;
use serde_json::Value;
use serde_json::json;

/// The corpus block job with a ball end mill and a waterline `finish` on its part, read from
/// `file` (`bytes`) as `format`.
fn job(file: &str, format: &str, bytes: &[u8]) -> Value {
    let mut v: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/01-block/job.json")).unwrap();
    v["parts"][0]["source"] =
        json!({ "path": file, "sha256": sha256::hex(bytes), "format": format });
    v["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 6 });
    v["setups"][0]["operations"] = json!([{
        "id": "finish", "tool": "flat6", "kind": { "waterline": {} },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "step_down": 5 }
    }]);
    v
}

fn open(file: &str, format: &str, bytes: &[u8]) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    let job = serde_json::to_vec(&job(file, format, bytes)).unwrap();
    host.files.insert("/w/job.json".into(), job);
    host.files.insert(format!("/w/{file}"), bytes.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

fn step_box() -> Vec<u8> {
    pathcraft_import::step::box_file([100.0, 60.0, 20.0], false).into_bytes()
}

/// The block as a STEP box (faces: 0 bottom, 1 top, 2 front −Y, 3 back +Y, 4 left −X,
/// 5 right +X), its waterline `finish` selected.
fn finish() -> Harness<'static, Shell> {
    let mut h = open("block.step", "step", &step_box());
    Script::new(&mut h).click("Operation finish");
    h
}

fn geometry(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap()["setups"][0]["operations"][0]["geometry"].clone()
}

fn chosen(h: &Harness<'_, Shell>) -> Option<Vec<usize>> {
    h.state().geometry_mode().map(|m| m.chosen.clone())
}

fn click_face(s: &mut Script<'_, '_>, face: usize) {
    let pos = solid_face_pos(s.h.state_mut(), "block", face)
        .unwrap_or_else(|| panic!("face {} is not in front", face + 1));
    s.click_at("click a face in the 3D view", pos, Modifiers::NONE);
}

fn edits(h: &Harness<'_, Shell>) -> Vec<(String, Value)> {
    let ids = ["job.edit", "op.update", "op.add"];
    h.state()
        .log()
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

fn unsaved(h: &Harness<'_, Shell>) -> bool {
    h.query_by_label(crate::editors::UNSAVED).is_some()
}

/// The mode starts on the part's faces with none chosen (the operation takes all of the
/// part), names what a click adds, has no chip (faces are the one kind a waterline uses) and
/// runs no command.
#[test]
fn select_geometry_starts_the_mode_on_the_parts_faces() {
    let mut h = finish();
    let hash = sha256::hex(&step_box());
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(
        (m.form.as_str(), m.part.as_str(), m.count),
        ("op:finish", "block", 6)
    );
    // Said before anyone calculates: what the faces limit the waterline to (M2h.12).
    let note = crate::editors::fields::FACES_NOTE;
    assert!(note.contains("only near the chosen faces") && note.contains("warning"));
    {
        use crate::harness::egui_kittest::kittest::by;
        let said = s.h.query_all(by().predicate(|n| {
            let has =
                |t: Option<String>| t.is_some_and(|t| t.contains("only near the chosen faces"));
            has(n.label()) || has(n.description()) || has(n.value())
        }));
        assert!(said.count() >= 1, "the editor does not show the note");
    }
    let ctx = crate::editors::fields::OpContext::default();
    let fields = format!("{:?}", crate::editors::fields::op_fields("waterline", &ctx));
    assert!(
        fields.contains(note),
        "the waterline's editor does not say it"
    );
    let other = format!("{:?}", crate::editors::fields::op_fields("pocket", &ctx));
    assert!(!other.contains(note));
    assert_eq!(m.faces.as_deref(), Some(hash.as_str()));
    assert_eq!(m.chosen, [] as [usize; 0]);
    s.h.get_by_label("Choose the geometry of finish");
    s.h.get_by_label("Click faces to add or remove them");
    s.h.get_by_label("0 of 6 faces of block chosen");
    assert!(s.h.query_by_label(PickKind::Face.name()).is_none());
    // Nothing chosen: Done waits.
    assert!(s.h.get_by_label(DONE).accesskit_node().is_disabled());
    let c = s.shell().view().choosing().cloned().unwrap();
    assert!(c.faces());
    assert_eq!(c.part, "block");
    assert_eq!(s.h.state().log().len(), before, "the mode runs no command");
}

/// A click on a face adds it, a click on a chosen one removes it, the hover names it; a click
/// beside the part does nothing.
#[test]
fn a_click_adds_or_removes_a_face() {
    let mut h = finish();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let top = solid_face_pos(s.h.state_mut(), "block", 1).unwrap();
    s.hover_at("hover the top", top);
    assert_eq!(
        s.shell().view().hovered(),
        Some(&Picked::Face {
            part: "block".into(),
            face: 1
        })
    );
    click_face(&mut s, 1);
    assert_eq!(chosen(s.h), Some(vec![1]));
    s.h.get_by_label("1 of 6 faces of block chosen");
    // A second face in front in this view, whichever it is.
    let side = (0..6)
        .filter(|&f| f != 1)
        .find(|&f| solid_face_pos(s.h.state_mut(), "block", f).is_some())
        .expect("a side face in front");
    click_face(&mut s, side);
    let mut both = vec![1, side];
    both.sort_unstable();
    assert_eq!(chosen(s.h), Some(both));
    click_face(&mut s, 1);
    assert_eq!(chosen(s.h), Some(vec![side]));
    let empty = crate::harness::empty_view_pos(s.shell()).unwrap();
    s.click_at("click beside the part", empty, Modifiers::NONE);
    assert_eq!(chosen(s.h), Some(vec![side]));
    assert_eq!(s.shell().selection(), &Selection::Op("finish".into()));
    assert!(edits(s.h).is_empty());
}

/// Done puts the faces and their file into the form, Apply sends them in one command, and the
/// mode starts again with them. All of the part takes the file out with the faces.
#[test]
fn done_and_apply_store_the_faces_with_their_file() {
    let mut h = finish();
    let hash = sha256::hex(&step_box());
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, 1);
    s.click(DONE);
    assert!(s.shell().geometry_mode().is_none());
    assert!(unsaved(s.h));
    // Numbered from 1 for people, never typed.
    s.h.get_by_label("1 face: 2");
    assert!(edits(s.h).is_empty());
    s.click("Apply operation");
    let stored = json!({ "select": { "faces": [1] }, "faces_sha256": hash });
    assert_eq!(
        edits(s.h),
        [(
            "op.update".to_owned(),
            json!({ "id": "finish", "changes": { "geometry": stored } })
        )]
    );
    assert_eq!(geometry(s.h), stored);
    // The job stays valid: the faces count in the part's file.
    let v =
        s.h.state_mut()
            .call("job.validate", json!({ "session": true }));
    assert!(v.is_ok(), "{v:?}");
    // Chosen again from what is stored; the same choice changes nothing.
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(vec![1]));
    s.click(DONE);
    assert!(!unsaved(s.h));
    // All of the part: the faces go, and their file with them.
    s.choose("Selection", "All of the part");
    s.click("Apply operation");
    assert_eq!(geometry(s.h), json!({ "select": "all" }));
    // Undo brings both back together.
    s.click("Undo");
    assert_eq!(geometry(s.h), stored);
}

/// Up and Down move through the faces, Space and Enter add or remove the current one, Escape
/// cancels and keeps the form.
#[test]
fn the_keyboard_moves_through_the_faces() {
    let mut h = finish();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let current = |s: &Script<'_, '_>| s.shell().geometry_mode().unwrap().current;
    s.key("next face", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(0));
    s.key("previous face", Modifiers::NONE, Key::ArrowUp);
    assert_eq!(current(&s), Some(5));
    s.key("add it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), Some(vec![5]));
    s.key("next face", Modifiers::NONE, Key::ArrowDown);
    s.key("add it", Modifiers::NONE, Key::Enter);
    assert_eq!(chosen(s.h), Some(vec![0, 5]));
    s.key("remove it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), Some(vec![5]));
    assert!(crate::geometry_mode::KEYS_FACES.contains("Up and Down"));
    s.key("cancel", Modifiers::NONE, Key::Escape);
    assert!(s.shell().geometry_mode().is_none());
    assert!(!unsaved(s.h));
    assert!(edits(s.h).is_empty());
}

/// Cancel keeps what the operation chose.
#[test]
fn cancel_keeps_the_form() {
    let mut h = finish();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, 1);
    s.click(CANCEL);
    assert!(s.shell().geometry_mode().is_none());
    assert!(!unsaved(s.h));
    // As the job was opened: all of the part, no faces and no file of them.
    assert_eq!(geometry(s.h), json!({ "select": "all" }));
}

/// A mesh states no faces: the button is there and says why it cannot start; the operation
/// works on the whole part.
#[test]
fn a_mesh_part_offers_no_faces_and_says_why() {
    let stl = include_bytes!("../../../corpus/01-block/part.stl");
    let mut h = open("part.stl", "stl", stl);
    Script::new(&mut h).click("Operation finish");
    let button = h.get_by_label(SELECT_GEOMETRY);
    assert!(button.accesskit_node().is_disabled());
    let why = h
        .state()
        .choose_why_not(
            "op:finish",
            &h.state().job().unwrap()["setups"][0]["operations"][0],
        )
        .unwrap();
    assert!(why.contains("mesh") && why.contains("STEP"), "{why}");
    assert!(h.state().geometry_mode().is_none());
}

/// The other 3D operations have no geometry to choose: no button.
#[test]
fn only_a_waterline_chooses_faces() {
    let mut v = job("block.step", "step", &step_box());
    v["setups"][0]["operations"][0]["kind"] = json!({ "dropcutter": { "stepover": 1 } });
    v["setups"][0]["operations"][0]["heights"] = json!({});
    let mut host = MemHost::default();
    host.files
        .insert("/w/job.json".into(), serde_json::to_vec(&v).unwrap());
    host.files.insert("/w/block.step".into(), step_box());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation finish");
    assert!(h.query_by_label(SELECT_GEOMETRY).is_none());
}

/// A job whose selection counts in another file than its part's is not opened: the problem is
/// `selection_stale` at the selection, never faces of the new file.
#[test]
fn a_job_with_a_stale_selection_is_refused() {
    let bytes = step_box();
    let mut v = job("block.step", "step", &bytes);
    v["setups"][0]["operations"][0]["geometry"] =
        json!({ "select": { "faces": [0, 3] }, "faces_sha256": "0".repeat(64) });
    let mut host = MemHost::default();
    host.files
        .insert("/w/job.json".into(), serde_json::to_vec(&v).unwrap());
    host.files.insert("/w/block.step".into(), bytes);
    let mut h = harness_sized(shell_with(host), TALL);
    let e = h
        .state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap_err();
    assert_eq!(e.diagnostics.len(), 1, "{e:?}");
    assert_eq!(e.diagnostics[0].code, "selection_stale");
}

/// The operation is given another part while its faces are those of the first: applying that
/// alone is refused (the faces count in the first part's file), the mode on the new part
/// starts with no face and says what the choice replaces, and the faces chosen there are
/// stored with the new part's file, in one command.
#[test]
fn faces_are_chosen_again_for_another_part() {
    let first = step_box();
    // Taller than the block, so its top is in front of it (a face behind another part is not
    // picked).
    let second = pathcraft_import::step::box_file([80.0, 40.0, 30.0], false).into_bytes();
    let mut v = job("block.step", "step", &first);
    v["parts"].as_array_mut().unwrap().push(json!({
        "id": "other",
        "source": { "path": "other.step", "sha256": sha256::hex(&second), "format": "step" }
    }));
    v["setups"][0]["operations"][0]["geometry"] = json!({
        "part": "block", "select": { "faces": [1] }, "faces_sha256": sha256::hex(&first)
    });
    let mut host = MemHost::default();
    host.files
        .insert("/w/job.json".into(), serde_json::to_vec(&v).unwrap());
    host.files.insert("/w/block.step".into(), first);
    host.files.insert("/w/other.step".into(), second.clone());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    let before = geometry(&h);
    let mut s = Script::new(&mut h);
    s.click("Operation finish");
    s.choose("Geometry part", "other");
    // The part alone: the job would read face 2 of another file. Refused, nothing changes.
    s.click("Apply operation");
    assert_eq!(geometry(s.h), before);
    let codes: Vec<String> = s
        .shell()
        .messages()
        .problems()
        .map(|m| m.code.clone())
        .collect();
    assert!(codes.iter().any(|c| c == "selection_stale"), "{codes:?}");
    // Chosen again on the new part.
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!((m.part.as_str(), m.chosen.len()), ("other", 0));
    s.h.get_by_label(
        "0 of 6 faces of other chosen; they replace the faces chosen in another file of the part",
    );
    let pos = solid_face_pos(s.h.state_mut(), "other", 1).unwrap();
    s.click_at("click a face in the 3D view", pos, Modifiers::NONE);
    s.click(DONE);
    s.click("Apply operation");
    assert_eq!(
        geometry(s.h),
        json!({
            "part": "other", "select": { "faces": [1] }, "faces_sha256": sha256::hex(&second)
        })
    );
    // One edit: the refused apply changed nothing and is no edit.
    assert_eq!(edits(s.h).len(), 1);
}
