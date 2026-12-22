//! M2j.17: the B-rep edges of a STEP solid in the 3D view, without a renderer: what the scene
//! says of them, the edge under the pointer while a chamfer chooses its edges ([`Choosing`]),
//! what hides an edge, and the chain round the flat face above an edge that a click picks.

use super::filter::PickKind;
use super::filter::PickKinds;
use super::filter::usable_by;
use super::pick::PickScene;
use super::pick::Picked;
use super::pick_tests::scene;
use super::pick_tests::top_camera;
use super::scene::Edge;
use super::scene::Scene;
use super::*;
use pathcraft_engine::base64;
use serde_json::json;

/// The pick tests' cube (vertex `i` at x = 10·bit 0, y = 10·bit 1, z = 10·bit 2) with its six
/// faces (0 bottom, 1 top, 2 front −Y, 3 back +Y, 4 left −X, 5 right +X), its twelve edges
/// (each the two corners two faces share, ascending by its faces) and the top as its one
/// floor.
fn edged() -> Scene {
    let mut s = scene();
    let solid = &mut s.solids[0];
    solid.faces = vec![2; 6];
    solid.faces_sha256 = "ab".repeat(32);
    let corners = |f: usize| -> std::collections::BTreeSet<u32> {
        solid.triangles[2 * f..2 * f + 2]
            .iter()
            .flatten()
            .copied()
            .collect()
    };
    let mut edges = Vec::new();
    for a in 0..6 {
        for b in a + 1..6 {
            let shared: Vec<u32> = corners(a).intersection(&corners(b)).copied().collect();
            if shared.len() == 2 {
                edges.push(Edge {
                    vertices: shared,
                    faces: vec![a, b],
                });
            }
        }
    }
    assert_eq!(edges.len(), 12);
    solid.edges = edges;
    solid.face_kinds = (0..6)
        .map(|f| super::scene::FaceKind {
            kind: if f == 1 {
                super::scene::FaceKindName::Floor
            } else {
                super::scene::FaceKindName::Wall
            },
            height: None,
            angle_deg: None,
            low: None,
            high: None,
            normal: None,
            neighbours: Vec::new(),
        })
        .collect();
    s
}

/// The edges of the cube's top (both corners at z = 10), by index.
fn top_edges(s: &Scene) -> Vec<usize> {
    let solid = &s.solids[0];
    (0..solid.edges.len())
        .filter(|&i| {
            solid.edges[i]
                .vertices
                .iter()
                .all(|&v| solid.vertices[v as usize][2] == 10.0)
        })
        .collect()
}

/// The index of the edge between faces `a` and `b`.
fn between(s: &Scene, a: usize, b: usize) -> usize {
    s.solids[0]
        .edges
        .iter()
        .position(|e| e.faces == [a, b])
        .unwrap()
}

/// A chamfer's choosing of the cube's edges, its chip on or off (the mode keeps `Edge` alone
/// for a solid).
fn choosing(on: bool) -> Choosing {
    let usable = PickKinds::of(&[PickKind::Edge]);
    Choosing {
        op: "chamfer".into(),
        usable,
        kinds: if on { usable } else { PickKinds::NONE },
        part: "cube".into(),
        chosen: Vec::new(),
        current: None,
        picking: crate::view3d::groups::Picking::of("chamfer"),
    }
}

fn view_of(s: Scene) -> View3d {
    let mut v = View3d::new();
    v.set_pick_scene(PickScene::new(s));
    v.camera = top_camera();
    v.aspect = 1.0;
    v
}

fn at(v: &mut View3d, p: [f64; 3]) -> Option<Picked> {
    let [x, y, _] = v.camera.project(p, 1.0);
    v.pick([x, y], 0.5)
}

fn edge(edge: usize) -> Option<Picked> {
    Some(Picked::Edge {
        part: "cube".into(),
        edge,
    })
}

/// A chamfer uses a drawing's contours or a solid's edges; an edge is its own kind and names
/// itself from 1.
#[test]
fn a_chamfer_uses_contours_or_edges() {
    assert_eq!(
        usable_by("chamfer"),
        PickKinds::of(&[PickKind::Contour, PickKind::Edge])
    );
    assert!(choosing(true).edges());
    assert!(!choosing(true).faces());
    assert_eq!(PickKind::Edge.name(), "Pick edges");
    assert_eq!(PickKind::of(&edge(0).unwrap()), PickKind::Edge);
    assert_eq!(edge(4).unwrap().describe(), "Edge 5 of cube");
}

/// From above, the pointer on the middle of the top's front edge picks that edge, not the
/// bottom edge under it (further from the eye) nor the face; away from every edge nothing is
/// picked. With the chip off nothing is picked either; outside the mode a click on the top
/// picks the part.
#[test]
fn the_pointer_picks_the_edge_in_front() {
    let s = edged();
    let front_top = between(&s, 1, 2);
    let mut v = view_of(s);
    v.set_choosing(Some(choosing(true)));
    assert_eq!(at(&mut v, [5.0, 0.0, 10.0]), edge(front_top));
    assert_eq!(at(&mut v, [5.0, 5.0, 10.0]), None);
    v.set_choosing(Some(choosing(false)));
    assert_eq!(at(&mut v, [5.0, 0.0, 10.0]), None);
    v.set_choosing(None);
    assert_eq!(
        at(&mut v, [5.0, 5.0, 10.0]),
        Some(Picked::Part { id: "cube".into() })
    );
}

/// An edge behind the part's own faces is not picked: from the front, the back's bottom edge
/// lies behind the front face.
#[test]
fn an_edge_behind_a_face_is_not_picked() {
    let s = edged();
    let back_bottom = between(&s, 0, 3);
    let front_bottom = between(&s, 0, 2);
    let mut v = view_of(s);
    v.camera.set_view(super::camera::StandardView::Front);
    v.set_choosing(Some(choosing(true)));
    // Front view: x right, z up; both bottom edges project onto z = 0.
    let picked = at(&mut v, [5.0, 0.0, 0.0]);
    assert_eq!(picked, edge(front_bottom));
    assert_ne!(picked, edge(back_bottom));
}

/// A click on a top edge picks the top's whole outline: the four edges of the floor face above
/// it. An edge with no floor among its faces (a vertical one between two walls, a bottom one
/// under a wall) picks nothing and says why; a scene without face kinds says that.
#[test]
fn a_click_picks_the_chain_round_the_floor_above() {
    let s = edged();
    let mut top = top_edges(&s);
    top.sort_unstable();
    let vertical = between(&s, 2, 4);
    let bottom = between(&s, 0, 2);
    let mut no_kinds = s.clone();
    no_kinds.solids[0].face_kinds.clear();
    let scene = PickScene::new(s);
    for &e in &top {
        assert_eq!(scene.edge_chain("cube", e), Ok(top.clone()), "{e}");
    }
    for e in [vertical, bottom] {
        let why = scene.edge_chain("cube", e).unwrap_err();
        assert!(why.contains("no flat face above it"), "{why}");
    }
    assert!(scene.edge_chain("cube", 99).is_err());
    assert!(scene.edge_chain("nothing", 0).is_err());
    let why = PickScene::new(no_kinds)
        .edge_chain("cube", top[0])
        .unwrap_err();
    assert!(why.contains("does not say which faces are flat"), "{why}");
}

/// An edge's outline is its chords; the counts and the file are the scene's.
#[test]
fn an_edges_outline_is_its_chords() {
    let s = edged();
    let e = between(&s, 1, 2);
    let scene = PickScene::new(s);
    assert_eq!(scene.edge_count("cube"), 12);
    assert_eq!(scene.edges_sha256("cube"), Some("ab".repeat(32).as_str()));
    assert_eq!(scene.edge_count("outline"), 0);
    let lines = scene.outline(&edge(e).unwrap());
    assert_eq!(lines.len(), 1);
    let [a, b] = lines[0];
    assert!(
        a[1] == 0.0 && b[1] == 0.0 && a[2] == 10.0 && b[2] == 10.0,
        "{lines:?}"
    );
    assert!(scene.edge_lines("cube", 12).is_empty());
}

fn u32_b64(v: &[u32]) -> String {
    base64::encode(&v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())
}

/// A two-triangle solid (four vertices, faces of one triangle each) with `extra` members.
fn value(extra: serde_json::Value) -> serde_json::Value {
    let vs: Vec<u8> = [
        0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
    ]
    .iter()
    .flat_map(|x| x.to_le_bytes())
    .collect();
    let mut part = json!({
        "id": "p", "kind": "solid",
        "bbox": { "min": [0, 0, 0], "max": [1, 1, 0] },
        "vertices_f32": base64::encode(&vs),
        "triangles_u32": u32_b64(&[0, 1, 2, 0, 2, 3]),
        "triangles": 2,
        "face_triangles": [1, 1],
        "faces_sha256": "ab".repeat(32)
    });
    for (k, v) in extra.as_object().unwrap() {
        part[k] = v.clone();
    }
    json!({ "setup": "top", "frame": "workpiece", "parts": [part] })
}

/// The scene reads a STEP solid's edges and which faces are floors, or refuses them with the
/// place: a vertex or face past the part's, an edge of one point, edges without faces, face
/// kinds of another count.
#[test]
fn the_scene_reads_a_solids_edges_or_refuses_them() {
    let ok = value(json!({
        "edges": [{ "vertices": [0, 2], "faces": [0, 1] }, { "vertices": [0, 1, 2], "faces": [0] }],
        "face_kinds": [
            { "kind": "floor", "neighbours": [1] },
            { "kind": "wall", "neighbours": [0] }
        ]
    }));
    let s = Scene::from_value(&ok).unwrap();
    assert_eq!(s.solids[0].edges.len(), 2);
    assert_eq!(s.solids[0].edges[1].vertices, vec![0, 1, 2]);
    let kinds: Vec<_> = s.solids[0].face_kinds.iter().map(|k| k.kind).collect();
    assert_eq!(
        kinds,
        [
            super::scene::FaceKindName::Floor,
            super::scene::FaceKindName::Wall
        ]
    );
    for (bad, what) in [
        (
            json!({ "edges": [{ "vertices": [0, 4], "faces": [0] }] }),
            "edges/0/vertices/1",
        ),
        (
            json!({ "edges": [{ "vertices": [0, 1], "faces": [2] }] }),
            "edges/0/faces/0",
        ),
        (
            json!({ "edges": [{ "vertices": [0], "faces": [0] }] }),
            "fewer than two",
        ),
        (
            json!({ "edges": [{ "faces": [0] }] }),
            "edges/0/vertices is not a list",
        ),
        (json!({ "edges": {} }), "edges is not a list"),
        (
            json!({ "face_kinds": [{ "kind": "floor", "neighbours": [] }] }),
            "1 faces read",
        ),
        (json!({ "face_kinds": [{}, {}] }), "face_kinds/0/kind"),
    ] {
        let e = Scene::from_value(&value(bad.clone())).unwrap_err();
        assert!(e.contains(what), "{bad}: {e}");
    }
    // Edges need the faces they bound.
    let mut v = value(json!({ "edges": [{ "vertices": [0, 1], "faces": [0] }] }));
    v["parts"][0]
        .as_object_mut()
        .unwrap()
        .remove("face_triangles");
    v["parts"][0]
        .as_object_mut()
        .unwrap()
        .remove("faces_sha256");
    let e = Scene::from_value(&v).unwrap_err();
    assert!(e.contains("no face_triangles"), "{e}");
}
