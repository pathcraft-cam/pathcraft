//! M2j.10 through the headless harness: a profile on a 3D part picks its loops of walls in the
//! 3D view. A click on a wall takes its whole loop and a second click lets it go, the hover
//! shows the loop a click would take, a face a profile cannot use is refused with the reason
//! in the banner, and *Done* fills in the side and the bottom from the walls, which stay
//! editable, before *Apply* sends one command. The part is corpus 40's plate: 60 × 40 × 10 mm
//! with a 20 × 20 mm pocket 4 mm deep, its origin at the stock's top, its profile round the four
//! outer walls.

use crate::Shell;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::harness::solid_face_pos;
use crate::view3d::groups;
use crate::view3d::groups::Picking;
use crate::view3d::scene::FaceKindName;
use egui::Modifiers;
use serde_json::Value;
use serde_json::json;

const JOB: &[u8] = include_bytes!("../../../corpus/40-profile-walls/job.json");
const STL: &[u8] = include_bytes!("../../../corpus/40-profile-walls/part.stl");

/// Corpus 40 opened, its profile selected; its selection is the four outer walls.
fn profile() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/job.json").into(), JOB.to_vec());
    host.files.insert(
        format!("{}/w/part.stl", crate::harness::DRIVE),
        STL.to_vec(),
    );
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation cut-out");
    h
}

/// The plate's two loops of walls: round its outline and round the pocket.
fn loops(h: &Harness<'_, Shell>) -> (Vec<usize>, Vec<usize>) {
    let scene = h.state().view().pick_scene().unwrap();
    let walls: Vec<usize> = (0..scene.face_count("part"))
        .filter(|&f| {
            scene
                .face_kind("part", f)
                .is_some_and(|k| k.kind == FaceKindName::Wall)
        })
        .collect();
    let a = groups::wall_loop(scene, "part", walls[0]);
    let b: Vec<usize> = walls.iter().copied().filter(|w| !a.contains(w)).collect();
    let b = groups::wall_loop(scene, "part", b[0]);
    if groups::extent(scene, "part", &a) > groups::extent(scene, "part", &b) {
        (a, b)
    } else {
        (b, a)
    }
}

fn chosen(h: &Harness<'_, Shell>) -> Vec<usize> {
    h.state().geometry_mode().unwrap().chosen.clone()
}

fn click_face(s: &mut Script<'_, '_>, face: usize) {
    let pos = solid_face_pos(s.h.state_mut(), "part", face)
        .unwrap_or_else(|| panic!("face {} is not in front", face + 1));
    s.click_at("click a face in the 3D view", pos, Modifiers::NONE);
}

/// A profile on a 3D part picks faces, starting with the walls its selection names; each loop
/// is four walls, and the outer one stands round material, the pocket's round a cavity.
#[test]
fn a_profile_on_a_3d_part_picks_its_walls() {
    let mut h = profile();
    let (outer, inner) = loops(&h);
    assert_eq!((outer.len(), inner.len()), (4, 4));
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert!(m.picking == Picking::Profile && m.faces.is_some());
    assert_eq!(m.chosen, outer);
    s.h.get_by_label("Click faces to add or remove them");
    let scene = s.shell().view().pick_scene().unwrap();
    assert_eq!(groups::round_material(scene, "part", &outer), Some(true));
    assert_eq!(groups::round_material(scene, "part", &inner), Some(false));
}

/// A click on a wall lets its chosen loop go, a second takes the whole loop back; the hover
/// shows what a click takes (the view draws `Choosing::picking`'s group); a wall of the other
/// loop takes that loop alone.
#[test]
fn a_click_on_a_wall_picks_its_loop() {
    let mut h = profile();
    let (outer, inner) = loops(&h);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let front = *outer
        .iter()
        .find(|&&w| solid_face_pos(s.h.state_mut(), "part", w).is_some())
        .expect("an outer wall in front");
    click_face(&mut s, front);
    assert_eq!(chosen(s.h), [] as [usize; 0]);
    click_face(&mut s, front);
    assert_eq!(chosen(s.h), outer);
    let c = s.shell().view().choosing().cloned().unwrap();
    let scene = s.shell().view().pick_scene().unwrap().clone();
    assert_eq!(c.picking.group(&scene, "part", front), Ok(outer.clone()));
    let mut m = s.shell().geometry_mode().cloned().unwrap();
    m.choose(inner[0], &scene);
    let mut both = [outer.clone(), inner.clone()].concat();
    both.sort_unstable();
    assert_eq!(m.chosen, both);
    m.choose(inner[2], &scene);
    assert_eq!(m.chosen, outer);
}

/// A face a profile cannot use (the plate's top, a floor) is refused: nothing changes and the
/// banner says why, until a click picks again.
#[test]
fn a_floor_is_refused_with_the_reason() {
    let mut h = profile();
    let (outer, _) = loops(&h);
    let scene = h.state().view().pick_scene().unwrap().clone();
    let top = (0..scene.face_count("part"))
        .filter(|&f| {
            scene
                .face_kind("part", f)
                .is_some_and(|k| k.kind == FaceKindName::Floor)
        })
        .max_by(|&a, &b| {
            let z = |f: usize| scene.face_kind("part", f).unwrap().height.unwrap();
            z(a).total_cmp(&z(b))
        })
        .unwrap();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, top);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(m.chosen, outer, "nothing changed");
    let why = m.refused.clone().unwrap();
    assert!(
        why.contains(&format!("Face {} is a floor", top + 1))
            && why.contains("a profile takes the walls round the part or round a cavity"),
        "{why}"
    );
    s.h.get_by_label(&why);
}

/// *Done* fills in the side and the bottom from the walls (the outline's loop: outside, down to
/// the plate's underside at −10; the pocket's: inside, down to its floor at −4), and *Apply*
/// sends them in one command. Both stay editable: a bottom typed in instead is sent.
#[test]
fn done_fills_in_the_side_and_the_bottom() {
    let mut h = profile();
    let (outer, inner) = loops(&h);
    let mut s = Script::new(&mut h);
    let op = |h: &Harness<'_, Shell>| -> Value {
        h.state().job().unwrap()["setups"][0]["operations"][0].clone()
    };
    // The pocket's loop alone.
    s.click(SELECT_GEOMETRY);
    let scene = s.shell().view().pick_scene().unwrap().clone();
    let mut m = s.shell().geometry_mode().cloned().unwrap();
    m.choose(outer[0], &scene);
    m.choose(inner[0], &scene);
    assert_eq!(m.chosen, inner);
    assert_eq!(m.profile_values(&scene), Some(("inside", -4.0)));
    // The outline's, through the shell.
    let front = *outer
        .iter()
        .find(|&&w| solid_face_pos(s.h.state_mut(), "part", w).is_some())
        .unwrap();
    click_face(&mut s, front);
    click_face(&mut s, front);
    s.click(DONE);
    s.click("Apply operation");
    let sent =
        s.h.state()
            .log()
            .iter()
            .filter(|r| r.id == "op.update")
            .count();
    assert_eq!(sent, 1, "one command");
    assert_eq!(op(s.h)["kind"]["profile"]["side"], json!("outside"));
    assert_eq!(op(s.h)["heights"]["bottom"], json!(-10.0));
    s.type_into("Bottom (mm)", "-9");
    s.click("Apply operation");
    assert_eq!(op(s.h)["heights"]["bottom"], json!(-9.0));
}

/// A plain *Done* on the faces the mode started with keeps the values the user gave (a bottom
/// above the walls' foot, the side on the line): the engine then says they differ from the
/// faces (`faces_differ`). Only what the form leaves out is filled in.
#[test]
fn done_on_the_same_faces_keeps_the_users_values() {
    let mut h = profile();
    let mut s = Script::new(&mut h);
    s.type_into("Bottom (mm)", "-8");
    s.choose("Side", "On the line");
    s.click("Apply operation");
    s.click(SELECT_GEOMETRY);
    s.click(DONE);
    assert!(s.h.query_by_label(crate::editors::UNSAVED).is_none());
    let op = s.h.state().job().unwrap()["setups"][0]["operations"][0].clone();
    assert_eq!(op["heights"]["bottom"], json!(-8.0));
    assert_eq!(op["kind"]["profile"]["side"], json!("on"));
}

/// An outline and a hole picked together, on a STEP block with rounded corners and a hole
/// through it: the side is the outline's (`outside`, the hole being a cavity inside it), the
/// bottom the block's underside, and the job plans with no `faces_differ`. (Corpus 40's pocket
/// is blind: its loop with the outline's bottom would cut its floor, which the engine refuses.)
#[test]
fn an_outline_and_a_hole_together_are_outside() {
    let step = pathcraft_import::step::block_file([80.0, 40.0, 15.0], 5.0, &[[40.0, 20.0, 8.0]])
        .into_bytes();
    let mut job: Value =
        serde_json::from_slice(include_bytes!("../../../corpus/01-block/job.json")).unwrap();
    job["parts"][0]["source"] = json!({
        "path": "block.step", "sha256": pathcraft_engine::sha256::hex(&step), "format": "step"
    });
    job["setups"][0]["stock"]["shape"]["box"]["max"] = json!([100, 60, 16]);
    job["setups"][0]["operations"] = json!([{
        "id": "cut-out", "tool": "flat6", "kind": { "profile": { "side": "outside" } },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
        "heights": { "step_down": 5, "bottom": -16 }
    }]);
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        serde_json::to_vec(&job).unwrap(),
    );
    host.files
        .insert(format!("{}/w/block.step", crate::harness::DRIVE), step);
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Operation cut-out");
    let scene = h.state().view().pick_scene().unwrap().clone();
    let walls: Vec<usize> = (0..scene.face_count("block"))
        .filter(|&f| {
            scene
                .face_kind("block", f)
                .is_some_and(|k| k.kind == FaceKindName::Wall)
        })
        .collect();
    let first = groups::wall_loop(&scene, "block", walls[0]);
    let other: Vec<usize> = walls
        .iter()
        .copied()
        .filter(|w| !first.contains(w))
        .collect();
    let second = groups::wall_loop(&scene, "block", other[0]);
    let (outline, hole) = if first.len() > second.len() {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(
        (outline.len(), hole.len()),
        (8, 1),
        "four sides, four corners; the hole"
    );
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    for wall in [outline[0], hole[0]] {
        while s.shell().geometry_mode().unwrap().current != Some(wall) {
            s.key("next face", Modifiers::NONE, egui::Key::ArrowDown);
        }
        s.key("pick its loop", Modifiers::NONE, egui::Key::Space);
    }
    let mut both = [outline, hole].concat();
    both.sort_unstable();
    assert_eq!(chosen(s.h), both);
    s.type_into("Bottom (mm)", "");
    s.click(DONE);
    s.click("Apply operation");
    let op = s.h.state().job().unwrap()["setups"][0]["operations"][0].clone();
    assert_eq!(op["kind"]["profile"]["side"], json!("outside"));
    // The block's underside, the stock's top 16 above it.
    assert_eq!(op["heights"]["bottom"], json!(-16.0));
    let v =
        s.h.state_mut()
            .call("toolpath.generate", json!({ "session": true }))
            .unwrap();
    let codes: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["code"])
        .collect();
    assert!(!codes.contains(&&json!("faces_differ")), "{codes:?}");
}
