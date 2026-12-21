//! M2j.9 through the headless harness: a pocket on a 3D part picks its floor and walls in the
//! 3D view. *Select geometry* chooses faces of the part (not contours), a click on a floor takes
//! the walls bounding it and a second click lets them go, a face a pocket cannot use is
//! refused with the reason in the banner, and *Done* fills in the depth from the floor, which
//! stays editable, before *Apply* sends one command. The part is corpus 41's plate: 60 × 40 ×
//! 12 mm with a 30 × 20 mm pocket 6 mm deep, its origin at the stock's top.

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
use crate::view3d::filter::PickKind;
use crate::view3d::scene::FaceKindName;
use egui::Key;
use egui::Modifiers;
use serde_json::Value;
use serde_json::json;

const JOB: &[u8] = include_bytes!("../../../corpus/41-pocket-on-faces/job.json");
const STL: &[u8] = include_bytes!("../../../corpus/41-pocket-on-faces/part.stl");

/// Corpus 41 opened, its pocket selected; its selection is the floor, as the corpus job has it.
fn pocket() -> Harness<'static, Shell> {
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
    Script::new(&mut h).click("Operation pocket");
    h
}

/// The faces of the part of `kind`, by the scene's reading against +Z.
fn faces_of(h: &Harness<'_, Shell>, kind: FaceKindName) -> Vec<usize> {
    let scene = h.state().view().pick_scene().unwrap();
    (0..scene.face_count("part"))
        .filter(|&f| scene.face_kind("part", f).is_some_and(|k| k.kind == kind))
        .collect()
}

/// The pocket's floor (the floor at −6 in the view frame) and the walls bounding it (the walls
/// next to it that rise from it).
fn floor_and_walls(h: &Harness<'_, Shell>) -> (usize, Vec<usize>) {
    let scene = h.state().view().pick_scene().unwrap();
    let floor = faces_of(h, FaceKindName::Floor)
        .into_iter()
        .find(|&f| scene.face_kind("part", f).unwrap().height == Some(-6.0))
        .expect("the pocket's floor at -6");
    let walls: Vec<usize> = faces_of(h, FaceKindName::Wall)
        .into_iter()
        .filter(|&w| {
            let k = scene.face_kind("part", w).unwrap();
            k.neighbours.contains(&floor) && k.low == Some(-6.0)
        })
        .collect();
    (floor, walls)
}

fn chosen(h: &Harness<'_, Shell>) -> Vec<usize> {
    h.state().geometry_mode().unwrap().chosen.clone()
}

fn click_face(s: &mut Script<'_, '_>, face: usize) {
    let pos = solid_face_pos(s.h.state_mut(), "part", face)
        .unwrap_or_else(|| panic!("face {} is not in front", face + 1));
    s.click_at("click a face in the 3D view", pos, Modifiers::NONE);
}

fn sorted(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v
}

/// On a 3D part a pocket's *Select geometry* picks faces, not contours: one kind, no chip, and
/// the floor its selection names is chosen to start with.
#[test]
fn a_pocket_on_a_3d_part_picks_faces() {
    let mut h = pocket();
    let (floor, _) = floor_and_walls(&h);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert!(m.pocket && m.faces.is_some());
    assert!(m.usable.contains(PickKind::Face) && !m.usable.contains(PickKind::Contour));
    assert_eq!(m.chosen, [floor]);
    s.h.get_by_label("Click faces to add or remove them");
    assert!(s.h.query_by_label(PickKind::Face.name()).is_none());
    assert!(s.shell().view().choosing().unwrap().faces());
}

/// A click on the floor takes the walls bounding it (not the plate's outer walls, which go
/// down from its top); a click on a chosen floor lets it and its walls go; a wall is added
/// and removed alone.
#[test]
fn a_click_on_a_floor_picks_it_with_its_walls() {
    let mut h = pocket();
    let (floor, walls) = floor_and_walls(&h);
    assert_eq!(walls.len(), 4, "the pocket's four walls");
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    // Chosen to start with: the click lets it go.
    click_face(&mut s, floor);
    assert_eq!(chosen(s.h), [] as [usize; 0]);
    click_face(&mut s, floor);
    let all = sorted([vec![floor], walls.clone()].concat());
    assert_eq!(chosen(s.h), all);
    let outer: Vec<usize> = faces_of(s.h, FaceKindName::Wall)
        .into_iter()
        .filter(|w| !walls.contains(w))
        .collect();
    assert!(!outer.is_empty() && outer.iter().all(|w| !chosen(s.h).contains(w)));
    // A wall alone, by the keyboard (the current face moves with the clicks).
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(m.current, Some(floor));
    let scene = s.shell().view().pick_scene().unwrap().clone();
    let mut m = m;
    m.choose(walls[0], &scene);
    assert_eq!(
        m.chosen,
        sorted([vec![floor], walls[1..].to_vec()].concat())
    );
    m.choose(walls[0], &scene);
    assert_eq!(m.chosen, all);
    click_face(&mut s, floor);
    assert_eq!(chosen(s.h), [] as [usize; 0]);
}

/// A face a pocket cannot use (the plate's underside, turned away from the tool) is refused:
/// nothing is added and the banner says why, until a click picks again.
#[test]
fn a_face_a_pocket_cannot_use_is_refused_with_the_reason() {
    let mut h = pocket();
    let (floor, _) = floor_and_walls(&h);
    let under = faces_of(&h, FaceKindName::TurnedAway);
    assert_eq!(under.len(), 1, "the plate's underside");
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    // The keyboard reaches every face, the underside too.
    while s.shell().geometry_mode().unwrap().current != Some(under[0]) {
        s.key("next face", Modifiers::NONE, Key::ArrowDown);
    }
    s.key("pick it", Modifiers::NONE, Key::Space);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(m.chosen, [floor], "nothing added");
    let why = m.refused.clone().unwrap();
    assert!(
        why.contains(&format!("Face {}", under[0] + 1))
            && why.contains("faces away from the tool")
            && why.contains("a pocket takes a floor and the walls round it"),
        "{why}"
    );
    s.h.get_by_label(&why);
    click_face(&mut s, floor);
    assert_eq!(s.shell().geometry_mode().unwrap().refused, None);
    assert!(s.h.query_by_label(&why).is_none());
}

/// *Done* puts the floor and its walls into the form with the depth from the floor (−6 in the
/// workpiece frame, the stock's top at 0), as changes not applied yet, and *Apply* sends them
/// in one command. The depth stays editable: another value typed in is sent instead (the
/// engine then warns that it differs from the floor, D132).
#[test]
fn done_fills_in_the_depth_from_the_floor() {
    let mut h = pocket();
    let (floor, walls) = floor_and_walls(&h);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, floor);
    click_face(&mut s, floor);
    s.click(DONE);
    assert!(s.shell().geometry_mode().is_none());
    assert!(s.h.query_by_label(crate::editors::UNSAVED).is_some());
    let updates = |h: &Harness<'_, Shell>| {
        h.state()
            .log()
            .iter()
            .filter(|r| r.id == "op.update")
            .count()
    };
    s.click("Apply operation");
    assert_eq!(updates(s.h), 1, "one command");
    let op = |h: &Harness<'_, Shell>| -> Value {
        h.state().job().unwrap()["setups"][0]["operations"][0].clone()
    };
    assert_eq!(op(s.h)["heights"]["bottom"], json!(-6.0));
    let faces = op(s.h)["geometry"]["select"]["faces"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(faces, 1 + walls.len());
    s.type_into("Bottom (mm)", "-5");
    s.click("Apply operation");
    assert_eq!(updates(s.h), 2);
    assert_eq!(op(s.h)["heights"]["bottom"], json!(-5.0));
}
