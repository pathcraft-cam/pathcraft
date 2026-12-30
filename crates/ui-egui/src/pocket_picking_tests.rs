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
    pocket_from("top")
}

/// [`pocket`] with the WCS origin at the stock's `z` corner (`top`, `bottom`).
fn pocket_from(z: &str) -> Harness<'static, Shell> {
    let mut job: Value = serde_json::from_slice(JOB).unwrap();
    job["setups"][0]["wcs"]["origin"]["stock_corner"]["z"] = json!(z);
    let mut host = MemHost::default();
    host.files.insert(
        crate::abs!("/w/job.json").into(),
        serde_json::to_vec(&job).unwrap(),
    );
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

/// The pocket's floor (the lower of the two floors) and the walls bounding it (the walls next
/// to it that rise from it).
fn floor_and_walls(h: &Harness<'_, Shell>) -> (usize, Vec<usize>) {
    let scene = h.state().view().pick_scene().unwrap();
    let height = |f: usize| scene.face_kind("part", f).unwrap().height.unwrap();
    let floor = faces_of(h, FaceKindName::Floor)
        .into_iter()
        .min_by(|&a, &b| height(a).total_cmp(&height(b)))
        .expect("the pocket's floor");
    let walls: Vec<usize> = faces_of(h, FaceKindName::Wall)
        .into_iter()
        .filter(|&w| {
            let k = scene.face_kind("part", w).unwrap();
            k.neighbours.contains(&floor) && k.low == Some(height(floor))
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
    assert!(m.picking == crate::view3d::groups::Picking::Pocket && m.faces.is_some());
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

/// The depth is filled in the workpiece frame whatever the origin: with the WCS origin at the
/// stock's bottom the floor (6 mm up the 12 mm plate) is a bottom of 6, and the engine plans the
/// pocket to it without a `faces_differ` warning.
#[test]
fn the_depth_is_in_the_workpiece_frame() {
    let mut h = pocket_from("bottom");
    let (floor, _) = floor_and_walls(&h);
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, floor);
    click_face(&mut s, floor);
    s.click(DONE);
    s.click("Apply operation");
    let job = s.h.state().job().unwrap().clone();
    assert_eq!(
        job["setups"][0]["operations"][0]["heights"]["bottom"],
        json!(6.0)
    );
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

/// Floors at two heights (the plate's top and the pocket's floor) are chosen together: the
/// banner says the pocket takes one, and *Done* leaves the depth as it was.
#[test]
fn floors_at_two_heights_are_said_and_leave_the_depth() {
    let mut h = pocket();
    let (floor, _) = floor_and_walls(&h);
    let top = faces_of(&h, FaceKindName::Floor)
        .into_iter()
        .find(|&f| f != floor)
        .unwrap();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let scene = s.shell().view().pick_scene().unwrap().clone();
    let mut m = s.shell().geometry_mode().cloned().unwrap();
    m.choose(top, &scene);
    let two = m.floor_height(&scene).unwrap_err();
    assert!(two == (-6.0, 0.0) || two == (0.0, -6.0), "{two:?}");
    let note = m.floors_note(&scene).unwrap();
    assert!(
        note.contains("different heights") && note.contains("-6") && note.contains("0"),
        "{note}"
    );
    m.choose(top, &scene);
    assert_eq!(m.floor_height(&scene), Ok(Some(-6.0)));
    assert_eq!(m.floors_note(&scene), None);
}

/// A plain *Done* on the faces the mode started with keeps a depth the user gave (the engine
/// then warns that it differs from the floor); a choice of other faces fills it in again.
#[test]
fn done_on_the_same_faces_keeps_the_users_depth() {
    let mut h = pocket();
    let (floor, _) = floor_and_walls(&h);
    let mut s = Script::new(&mut h);
    s.type_into("Bottom (mm)", "-5");
    s.click("Apply operation");
    s.click(SELECT_GEOMETRY);
    s.click(DONE);
    let bottom = |h: &Harness<'_, Shell>| {
        h.state().job().unwrap()["setups"][0]["operations"][0]["heights"]["bottom"].clone()
    };
    assert!(s.h.query_by_label(crate::editors::UNSAVED).is_none());
    assert_eq!(bottom(s.h), json!(-5.0));
    // Other faces (the floor with its walls): the floor's depth again.
    s.click(SELECT_GEOMETRY);
    click_face(&mut s, floor);
    click_face(&mut s, floor);
    s.click(DONE);
    s.click("Apply operation");
    assert_eq!(bottom(s.h), json!(-6.0));
}

/// M2m.15: *All faces like this* adds every face like the current one, here every wall of the
/// plate after a click on one of the pocket's walls; the label at the pointer names a face's
/// kind and a slope's angle.
#[test]
fn all_faces_like_this_adds_the_faces_of_the_current_ones_kind() {
    let mut h = pocket();
    let (floor, walls) = floor_and_walls(&h);
    let every_wall = faces_of(&h, FaceKindName::Wall);
    assert!(
        every_wall.len() > walls.len(),
        "the plate's outer walls too"
    );
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    // No current face yet: no button.
    assert!(
        s.h.query_by_label(crate::geometry_mode::LIKE_THIS)
            .is_none()
    );
    click_face(&mut s, walls[0]);
    s.click(crate::geometry_mode::LIKE_THIS);
    assert_eq!(chosen(s.h), sorted([vec![floor], every_wall].concat()));
    // The words for each kind.
    let scene = s.shell().view().pick_scene().unwrap();
    let words = |f: usize| crate::view3d::groups::kind_words(scene.face_kind("part", f).unwrap());
    assert_eq!(words(floor), "floor");
    assert_eq!(words(walls[0]), "wall");
    let slope = crate::view3d::scene::FaceKind {
        kind: FaceKindName::Slope,
        height: None,
        angle_deg: Some(29.96),
        low: None,
        high: None,
        normal: None,
        neighbours: Vec::new(),
    };
    assert_eq!(
        crate::view3d::groups::kind_words(&slope),
        "slope 30° to the tool axis"
    );
}
