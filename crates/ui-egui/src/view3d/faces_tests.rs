//! M2h.11: the faces of a solid in the 3D view, without a renderer: what the scene says of
//! them, the face under the pointer while an operation that reads faces chooses its geometry
//! ([`Choosing`]), what hides a face, and a face's outline.

use super::camera::StandardView;
use super::filter::PickKind;
use super::filter::PickKinds;
use super::filter::usable_by;
use super::pick::PickScene;
use super::pick::Picked;
use super::pick_tests::scene;
use super::pick_tests::top_camera;
use super::scene::Scene;
use super::scene::Solid;
use super::*;
use pathcraft_engine::base64;
use serde_json::json;

/// The pick tests' cube with its six faces, two triangles each: 0 bottom, 1 top, 2 front (−Y),
/// 3 back (+Y), 4 left (−X), 5 right (+X).
fn faced() -> Scene {
    let mut s = scene();
    s.solids[0].faces = vec![2; 6];
    s.solids[0].faces_sha256 = "ab".repeat(32);
    s
}

fn view_of(s: Scene) -> View3d {
    let mut v = View3d::new();
    v.set_pick_scene(PickScene::new(s));
    v.camera = top_camera();
    v.aspect = 1.0;
    v
}

/// A waterline's choosing on the cube, its one chip's kind on or off.
fn choosing(on: bool) -> Choosing {
    let usable = usable_by("waterline");
    Choosing {
        op: "finish".into(),
        usable,
        kinds: if on { usable } else { PickKinds::NONE },
        part: "cube".into(),
        chosen: Vec::new(),
        current: None,
        picking: crate::view3d::groups::Picking::Faces,
    }
}

fn at(v: &mut View3d, p: [f64; 3]) -> Option<Picked> {
    let [x, y, _] = v.camera.project(p, 1.0);
    v.pick([x, y], 0.5)
}

fn face(face: usize) -> Option<Picked> {
    Some(Picked::Face {
        part: "cube".into(),
        face,
    })
}

const TOP: [f64; 3] = [3.0, 7.0, 10.0];

/// A waterline uses faces, and faces alone: one kind, so its banner has no chip.
#[test]
fn a_waterline_uses_faces() {
    assert_eq!(usable_by("waterline"), PickKinds::of(&[PickKind::Face]));
    assert!(choosing(true).faces());
    assert_eq!(PickKind::Face.name(), "Pick faces");
    assert_eq!(PickKind::of(&face(0).unwrap()), PickKind::Face);
    assert_eq!(face(0).unwrap().describe(), "Face 1 of cube");
}

/// The face under the pointer is the one the ray meets first: the top from above, the front
/// from the front, the right from the right. Outside the mode the same click picks the part.
#[test]
fn the_pointer_picks_the_face_in_front() {
    let mut v = view_of(faced());
    // Away from the drawing's contours and the toolpath, which win outside the mode.
    let outside = at(&mut v, TOP);
    assert_eq!(outside, Some(Picked::Part { id: "cube".into() }));
    v.set_choosing(Some(choosing(true)));
    assert_eq!(at(&mut v, TOP), face(1));
    // On the top's edge, where the drawing's contour would be picked: still the face.
    assert_eq!(at(&mut v, [9.8, 5.0, 10.0]), face(1));
    // Beside the cube: nothing, not the toolpath's cut there.
    assert_eq!(at(&mut v, [24.0, 0.25, 5.0]), None);
    for (standard, point, want) in [
        (StandardView::Front, [5.0, 0.0, 5.0], 2),
        (StandardView::Right, [10.0, 5.0, 5.0], 5),
    ] {
        v.camera.set_view(standard);
        assert_eq!(at(&mut v, point), face(want), "{standard:?}");
    }
    // Turned half round from those, and from below: the faces on the other sides.
    for (yaw, pitch, point, want) in [
        (v.camera.yaw, v.camera.pitch, [10.0, 5.0, 5.0], 5),
        (v.camera.yaw + std::f64::consts::PI, 0.0, [0.0, 5.0, 5.0], 4),
        (
            v.camera.yaw + std::f64::consts::FRAC_PI_2,
            0.0,
            [5.0, 10.0, 5.0],
            3,
        ),
        (
            v.camera.yaw,
            -std::f64::consts::FRAC_PI_2,
            [5.0, 5.0, 0.0],
            0,
        ),
    ] {
        v.camera.yaw = yaw;
        v.camera.pitch = pitch;
        assert_eq!(at(&mut v, point), face(want), "yaw {yaw} pitch {pitch}");
    }
    // Ending the mode leaves the view's own pick.
    v.camera = top_camera();
    v.set_choosing(None);
    assert_eq!(at(&mut v, TOP), outside);
}

/// What leaves a face out: its chip off, the solids not drawn, its part hidden. A click then
/// picks nothing; it never falls through to something else.
#[test]
fn a_face_is_picked_only_while_it_is_drawn_and_its_chip_is_on() {
    let mut v = view_of(faced());
    v.set_choosing(Some(choosing(false)));
    assert_eq!(at(&mut v, TOP), None);
    v.set_choosing(Some(choosing(true)));
    assert_eq!(at(&mut v, TOP), face(1));
    v.show_part = false;
    assert_eq!(at(&mut v, TOP), None);
    v.show_part = true;
    v.hidden_parts = vec!["cube".into()];
    assert_eq!(at(&mut v, TOP), None);
}

/// A face behind another part is not picked through it: a plate over the cube hides the
/// cube's top. Hidden with its eye, the plate hides nothing.
#[test]
fn a_face_behind_another_part_is_not_picked() {
    let mut s = faced();
    let vertices: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            [
                if i & 1 == 1 { 20.0 } else { -10.0 },
                if i & 2 == 2 { 20.0 } else { -10.0 },
                if i & 4 == 4 { 22.0 } else { 20.0 },
            ]
        })
        .collect();
    s.solids.push(Solid {
        id: "plate".into(),
        vertices,
        triangles: s.solids[0].triangles.clone(),
        faces: Vec::new(),
        planar_faces: Vec::new(),
        faces_sha256: String::new(),
        edges: Vec::new(),
        edges_note: None,
        face_kinds: Vec::new(),
    });
    let mut v = view_of(s);
    v.set_choosing(Some(choosing(true)));
    assert_eq!(at(&mut v, TOP), None);
    v.hidden_parts = vec!["plate".into()];
    assert_eq!(at(&mut v, TOP), face(1));
    // The plate, a mesh, has no faces of its own to choose.
    v.hidden_parts.clear();
    let mut on_plate = choosing(true);
    on_plate.part = "plate".into();
    v.set_choosing(Some(on_plate));
    assert_eq!(at(&mut v, TOP), None);
    assert_eq!(v.pick_scene().unwrap().face_count("plate"), 0);
    assert_eq!(v.pick_scene().unwrap().faces_sha256("plate"), None);
}

/// What the mode can use: a face of its part that the part has, while the chip is on; never
/// a contour, another part's face or a face past the part's.
#[test]
fn only_faces_of_the_part_are_pickable() {
    let s = PickScene::new(faced());
    let c = choosing(true);
    assert!(c.pickable(&s, &c.picked(0)));
    assert!(c.pickable(&s, &c.picked(5)));
    assert!(!c.pickable(&s, &c.picked(6)));
    assert!(!c.pickable(&s, &c.picked(usize::MAX)));
    assert!(!c.pickable(
        &s,
        &Picked::Face {
            part: "other".into(),
            face: 0
        }
    ));
    assert!(!c.pickable(
        &s,
        &Picked::Contour {
            part: "cube".into(),
            curve: 0
        }
    ));
    assert!(!c.pickable(&s, &Picked::Part { id: "cube".into() }));
    assert!(!choosing(false).pickable(&s, &c.picked(0)));
    // A contour's choosing does not take a face.
    let contours = Choosing {
        usable: usable_by("pocket"),
        kinds: usable_by("pocket"),
        part: "outline".into(),
        ..choosing(true)
    };
    assert!(!contours.faces());
    assert!(!contours.pickable(
        &s,
        &Picked::Face {
            part: "outline".into(),
            face: 0
        }
    ));
}

/// A face's outline is its boundary: the four edges of the cube's top, not the diagonal its
/// two triangles share. A face the part does not have has none.
#[test]
fn a_faces_outline_is_its_boundary() {
    let s = PickScene::new(faced());
    let mut edges = s.outline(&face(1).unwrap());
    assert_eq!(edges.len(), 4);
    for [a, b] in &mut edges {
        assert_eq!((a[2], b[2]), (10.0, 10.0));
        // An edge of the square runs along one axis.
        let along = (0..2).filter(|&k| a[k] != b[k]).count();
        assert_eq!(along, 1, "{a:?} {b:?}");
    }
    assert!(s.outline(&face(6).unwrap()).is_empty());
    assert_eq!(s.face_triangles("cube", 1).count(), 2);
    assert_eq!(s.face_triangles("cube", 6).count(), 0);
    assert_eq!(s.face_triangles("none", 0).count(), 0);
    assert_eq!(s.face_count("cube"), 6);
    assert_eq!(s.faces_sha256("cube"), Some("ab".repeat(32).as_str()));
}

fn u32_b64(values: &[u32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    base64::encode(&bytes)
}

/// A `view.scene` value of one triangle pair, with `extra` members on the part.
fn value(extra: Value) -> Value {
    let corners: Vec<u8> = [
        0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect();
    let mut part = json!({
        "id": "p", "kind": "solid",
        "bbox": { "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0] },
        "vertices_f32": base64::encode(&corners),
        "triangles_u32": u32_b64(&[0, 1, 2, 0, 2, 3]), "triangles": 2
    });
    for (k, v) in extra.as_object().unwrap() {
        part[k] = v.clone();
    }
    json!({ "setup": "", "frame": "job", "parts": [part] })
}

/// The scene's faces are read as they are given, and anything that does not fit is an error
/// of the scene: runs that do not add up to the triangles, faces without their file, a file
/// without faces, a count that is none. A part without faces has none.
#[test]
fn the_scene_reads_a_solids_faces_or_refuses_them() {
    let sha = "0f".repeat(32);
    let s = Scene::from_value(&value(
        json!({ "face_triangles": [1, 0, 1], "faces_sha256": sha }),
    ))
    .unwrap();
    assert_eq!(s.solids[0].faces, vec![1, 0, 1]);
    assert_eq!(s.solids[0].faces_sha256, sha);
    // The empty face holds no triangle: triangle 1 is face 2's.
    let p = PickScene::new(s);
    assert_eq!(p.face_count("p"), 3);
    assert_eq!(p.face_triangles("p", 1).count(), 0);
    assert_eq!(p.face_triangles("p", 2).count(), 1);
    let none = Scene::from_value(&value(json!({}))).unwrap();
    assert!(none.solids[0].faces.is_empty());
    for (bad, what) in [
        (
            json!({ "face_triangles": [1, 2], "faces_sha256": sha }),
            "3 triangles",
        ),
        (
            json!({ "face_triangles": [1], "faces_sha256": sha }),
            "1 triangles",
        ),
        (json!({ "face_triangles": [1, 1] }), "faces_sha256"),
        (json!({ "faces_sha256": sha }), "face_triangles"),
        (
            json!({ "face_triangles": [1, -1], "faces_sha256": sha }),
            "not a count",
        ),
        (
            json!({ "face_triangles": [1, 1.5], "faces_sha256": sha }),
            "not a count",
        ),
        (
            json!({ "face_triangles": "2", "faces_sha256": sha }),
            "not a list",
        ),
        (
            json!({ "face_triangles": [1, 1], "faces_sha256": 7 }),
            "faces_sha256",
        ),
    ] {
        let e = Scene::from_value(&value(bad.clone())).unwrap_err();
        assert!(e.contains(what), "{bad}: {e}");
    }
}

/// A mesh part's `planar_faces` are sets of triangles; a selection names a face by any of
/// them and records the first (M2h.11). Sets that do not fit the part are an error of the
/// scene, never faces: past the triangles, out of order, in two faces, empty, beside
/// `face_triangles`, without their file, not lists.
#[test]
fn the_scene_reads_a_meshs_planar_faces_or_refuses_them() {
    let sha = "0f".repeat(32);
    let s = Scene::from_value(&value(
        json!({ "planar_faces": [[0], [1]], "faces_sha256": sha }),
    ))
    .unwrap();
    assert_eq!(s.solids[0].planar_faces, vec![vec![0], vec![1]]);
    assert!(s.solids[0].faces.is_empty());
    let p = PickScene::new(s);
    assert_eq!(p.face_count("p"), 2);
    assert_eq!(p.faces_sha256("p"), Some(sha.as_str()));
    assert_eq!(p.face_triangles("p", 1).count(), 1);
    assert_eq!(p.face_triangles("p", 2).count(), 0);
    assert_eq!(
        (p.face_entry("p", 1), p.face_entry("p", 2)),
        (Some(1), None)
    );
    assert_eq!(
        (p.face_named("p", 0), p.face_named("p", 2)),
        (Some(0), None)
    );
    // One face of both triangles: either names it, the first is recorded.
    let p = PickScene::new(
        Scene::from_value(&value(
            json!({ "planar_faces": [[0, 1]], "faces_sha256": sha }),
        ))
        .unwrap(),
    );
    assert_eq!(p.face_count("p"), 1);
    assert_eq!(p.face_triangles("p", 0).count(), 2);
    assert_eq!(
        (p.face_named("p", 0), p.face_named("p", 1)),
        (Some(0), Some(0))
    );
    assert_eq!(p.face_entry("p", 0), Some(0));
    // A triangle on no planar face (a curved surface's facet) names none.
    let p = PickScene::new(
        Scene::from_value(&value(
            json!({ "planar_faces": [[1]], "faces_sha256": sha }),
        ))
        .unwrap(),
    );
    assert_eq!(
        (p.face_named("p", 0), p.face_entry("p", 0)),
        (None, Some(1))
    );
    // A STEP part's entries are the faces' indices.
    let p = PickScene::new(
        Scene::from_value(&value(
            json!({ "face_triangles": [1, 1], "faces_sha256": sha }),
        ))
        .unwrap(),
    );
    assert_eq!(
        (p.face_entry("p", 1), p.face_named("p", 1)),
        (Some(1), Some(1))
    );
    assert_eq!((p.face_entry("p", 2), p.face_named("p", 2)), (None, None));
    for (bad, what) in [
        (
            json!({ "planar_faces": [[2]], "faces_sha256": sha }),
            "no triangle",
        ),
        (
            json!({ "planar_faces": [[1, 0]], "faces_sha256": sha }),
            "out of order",
        ),
        (
            json!({ "planar_faces": [[0], [0]], "faces_sha256": sha }),
            "two faces",
        ),
        (
            json!({ "planar_faces": [[1], [0]], "faces_sha256": sha }),
            "out of the order",
        ),
        (
            json!({ "planar_faces": [[]], "faces_sha256": sha }),
            "without triangles",
        ),
        (
            json!({ "planar_faces": [[-1]], "faces_sha256": sha }),
            "no triangle",
        ),
        (
            json!({ "planar_faces": [[0.5]], "faces_sha256": sha }),
            "no triangle",
        ),
        (
            json!({ "planar_faces": [0], "faces_sha256": sha }),
            "not a list",
        ),
        (
            json!({ "planar_faces": "0", "faces_sha256": sha }),
            "not a list",
        ),
        (json!({ "planar_faces": [[0]] }), "faces_sha256"),
        (
            json!({ "planar_faces": [[0]], "face_triangles": [2], "faces_sha256": sha }),
            "both",
        ),
    ] {
        let e = Scene::from_value(&value(bad.clone())).unwrap_err();
        assert!(e.contains(what), "{bad}: {e}");
    }
}

/// The kinds whose geometry mode chooses faces are among the kinds the job format lets select
/// them (`pathcraft_job::OpKind::reads_faces`): the two lists are kept apart (the app reads the
/// job as JSON), and a kind never offers faces its job refuses. Profile, pocket and chamfer take
/// faces in the job (M2j.1) but are picked from faces only once their strategies cut them
/// (M2j.9–M2j.11); until then their geometry mode offers contours.
#[test]
fn the_kinds_that_choose_faces_are_those_the_job_takes_them_for() {
    let mut checked = 0;
    for (name, body) in [
        ("facing", json!({})),
        ("zlevel", json!({})),
        ("waterline", json!({})),
        ("dropcutter", json!({ "stepover": 1.0 })),
        ("pocket", json!({})),
        ("profile", json!({ "side": "outside" })),
        ("drill", json!({})),
    ] {
        let Ok(kind) = serde_json::from_value::<pathcraft_job::OpKind>(json!({ name: body }))
        else {
            panic!("{name}: not an operation kind as written here");
        };
        assert_eq!(kind.name(), name);
        let offered = usable_by(name).contains(PickKind::Face);
        assert!(!offered || kind.reads_faces(), "{name}");
        assert_eq!(
            offered,
            matches!(name, "waterline" | "dropcutter"),
            "{name}: the kinds the geometry mode picks faces for"
        );
        checked += 1;
    }
    assert_eq!(checked, 7);
}
