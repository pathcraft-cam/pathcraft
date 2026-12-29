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
    solid.face_kinds = (0..6).map(kind).collect();
    s
}

/// The cube's face `f` as the scene reads it on the table: the bottom turned away, the top a
/// floor at 10, the sides walls from 0 to 10.
fn kind(f: usize) -> super::scene::FaceKind {
    use super::scene::FaceKindName;
    let (kind, height, low, high) = match f {
        0 => (FaceKindName::TurnedAway, None, Some(0.0), Some(0.0)),
        1 => (FaceKindName::Floor, Some(10.0), Some(10.0), Some(10.0)),
        _ => (FaceKindName::Wall, None, Some(0.0), Some(10.0)),
    };
    super::scene::FaceKind {
        kind,
        height,
        angle_deg: None,
        low,
        high,
        normal: None,
        neighbours: Vec::new(),
    }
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

/// Zoomed out, the pick radius in mm grows past the part's thickness: an edge behind a face
/// stays hidden, since the ray's first hit is on a face that neither bounds it nor touches it
/// (no depth slack that grows with the zoom). From the top, with only the bottom edges let
/// through and a radius of 12 mm over the 10 mm cube, the front bottom edge (under the top
/// face) is not picked; the front top edge is.
#[test]
fn an_edge_behind_a_face_stays_hidden_zoomed_out() {
    let s = edged();
    let (front_bottom, front_top) = (between(&s, 0, 2), between(&s, 1, 2));
    let mut scene = PickScene::new(s);
    let camera = top_camera();
    let [x, y, _] = camera.project([5.0, 1.0, 10.0], 1.0);
    let pick = |scene: &mut PickScene, only: usize| {
        scene.pick_edge(&camera, 1.0, [x, y], 12.0, "cube", true, &[], |e| e == only)
    };
    assert_eq!(pick(&mut scene, front_bottom), None);
    assert_eq!(pick(&mut scene, front_top), edge(front_top));
}

/// A hidden edge nearer the pointer on screen gives way to the nearest visible one: from above,
/// tilted 2° off the vertical, the pointer just inside the top's back edge lies nearer on screen
/// to the back's bottom edge (hidden under the top) than to the back's top edge, and picks the
/// top edge.
#[test]
fn the_nearest_visible_edge_is_picked_past_a_hidden_one() {
    let s = edged();
    let back_top = between(&s, 1, 3);
    let mut scene = PickScene::new(s);
    let mut camera = top_camera();
    camera.pitch = 88.0_f64.to_radians();
    let [x, y, _] = camera.project([5.0, 9.7, 10.0], 1.0);
    let picked = scene.pick_edge(&camera, 1.0, [x, y], 0.5, "cube", true, &[], |_| true);
    assert_eq!(picked, edge(back_top));
}

/// A chain is never more than its edges' clicks: with the back face a wall from 10 to 20 (it
/// rises above the top), the top's back edge is that wall's foot, so a click on the front top
/// edge, whose chain would take it, is refused and names it.
#[test]
fn a_chain_with_a_walls_foot_is_refused() {
    let mut s = edged();
    s.solids[0].face_kinds[3].low = Some(10.0);
    s.solids[0].face_kinds[3].high = Some(20.0);
    let (front_top, back_top) = (between(&s, 1, 2), between(&s, 1, 3));
    let scene = PickScene::new(s);
    let why = scene.edge_chain("cube", front_top).unwrap_err();
    assert!(
        why.contains(&format!("along edge {}", back_top + 1)) && why.contains("the foot of a wall"),
        "{why}"
    );
    assert!(scene.edge_chain("cube", back_top).is_err());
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
        assert!(
            why.contains("where a wall meets the flat face above it"),
            "{why}"
        );
    }
    assert!(scene.edge_chain("cube", 99).is_err());
    assert!(scene.edge_chain("nothing", 0).is_err());
    let why = PickScene::new(no_kinds)
        .edge_chain("cube", top[0])
        .unwrap_err();
    assert!(why.contains("does not say which faces are flat"), "{why}");
    // The cube's bottom read as a pocket's floor at 0, the sides rising from it: its edges
    // are the walls' feet, concave, no chamfer's; the top still is.
    let mut pocket = edged();
    pocket.solids[0].face_kinds[0] = super::scene::FaceKind {
        kind: super::scene::FaceKindName::Floor,
        height: Some(0.0),
        ..kind(0)
    };
    let pocket = PickScene::new(pocket);
    let why = pocket.edge_chain("cube", bottom).unwrap_err();
    assert!(why.contains("the foot of a wall"), "{why}");
    assert_eq!(pocket.edge_chain("cube", top[0]), Ok(top.clone()));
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

/// A part's edges count their chords against the lines the scene has left (`MAX_LINES`, shared
/// with drawings): past them only that part's edges are left out, with the note why, which is
/// what the mode then says; a vertex index past 32 bits is an error, never dropped.
#[test]
fn edges_past_the_line_budget_are_left_out_with_a_note() {
    let part = json!({ "edges": [{ "vertices": [0, 1, 2], "faces": [0] }] });
    let mut budget = 2;
    let (edges, note) = super::scene::edges(&part, "/parts/0", 3, 1, &mut budget).unwrap();
    assert_eq!((edges.len(), note, budget), (1, None, 0));
    let mut budget = 1;
    let (edges, note) = super::scene::edges(&part, "/parts/0", 3, 1, &mut budget).unwrap();
    assert!(edges.is_empty());
    assert!(
        note.as_deref()
            .is_some_and(|n| n.contains("lines the 3D view has left"))
    );
    assert_eq!(budget, 1);
    let wide = json!({ "edges": [{ "vertices": [0, 1u64 << 33], "faces": [0] }] });
    let e = super::scene::edges(&wide, "/parts/0", usize::MAX, 1, &mut 10).unwrap_err();
    assert!(
        e.contains("edges/0/vertices/1: past the 32-bit range"),
        "{e}"
    );
    // The mode names the cause: edges left out, a part placed several times, a mesh.
    let mut s = edged();
    s.solids[0].edges.clear();
    s.solids[0].edges_note = note;
    let why = PickScene::new(s.clone()).no_edges_why("cube");
    assert!(why.contains("lines the 3D view has left"), "{why}");
    s.solids[0].edges_note = None;
    s.instances.push(super::scene::Instance {
        part: "cube".into(),
        id: "a".into(),
        bounds: Bounds {
            min: [0.0; 3],
            max: [10.0; 3],
        },
        first: 0,
        count: 12,
    });
    let why = PickScene::new(s.clone()).no_edges_why("cube");
    assert!(why.contains("placed as several instances"), "{why}");
    s.instances.clear();
    let why = PickScene::new(s.clone()).no_edges_why("cube");
    assert!(why.contains("gives no edges of cube"), "{why}");
    s.solids[0].faces.clear();
    let why = PickScene::new(s).no_edges_why("cube");
    assert!(why.contains("it is a mesh (STL or 3MF)"), "{why}");
}

/// The hover over an edge: its chain in the contour painter's hover stroke, and a label that
/// says what a click does or why it picks nothing.
#[test]
fn the_hover_shows_the_chain_and_what_a_click_does() {
    assert_eq!(
        super::edge_hover_stroke(),
        egui::Stroke::new(super::HOVER_WIDTH, crate::theme::color::WARNING)
    );
    let h = Picked::Edge {
        part: "cube".into(),
        edge: 2,
    };
    let chain: Result<Vec<usize>, String> = Ok(vec![1, 2, 5, 7]);
    let add = super::edge_label(&h, &[1], &chain);
    assert!(add.starts_with(&h.describe()), "{add}");
    assert!(add.ends_with("click to add its chain of 4"), "{add}");
    let remove = super::edge_label(&h, &[1, 2, 5, 7], &chain);
    assert!(
        remove.ends_with("click to remove its chain of 4"),
        "{remove}"
    );
    let none = super::edge_label(&h, &[], &Err("why".into()));
    assert!(none.ends_with("not a chamfer's edge"), "{none}");
}
