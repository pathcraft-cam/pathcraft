//! `view.scene`'s `curve_circles` (M2c.12): which curves of a drawing are full circles, as
//! drill recognises them; and which operations' frames the faces' kinds are read in (M6.16).

use super::circles_of;
use crate::Registry;
use crate::tests::ctx_with;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use serde_json::json;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// A circle of radius 1 about (2, 0) from two half arcs (bulge 1).
fn circle() -> Polyline {
    Polyline::new(
        vec![Vertex::arc(v(3.0, 0.0), 1.0), Vertex::arc(v(1.0, 0.0), 1.0)],
        true,
    )
    .unwrap()
}

#[test]
fn a_circle_of_two_half_arcs_is_a_circle() {
    assert_eq!(circles_of(&[circle()]), [0]);
    assert_eq!(circles_of(&[circle().reversed()]), [0]);
}

/// Four quarter arcs (an arc polygon) whose ends are off by far less than the fit tolerance
/// still make one circle; the same polygon with a vertex 0.01 mm off does not.
#[test]
fn an_arc_polygon_circle_within_tolerance_is_a_circle() {
    let q = m::tan(std::f64::consts::PI / 8.0);
    let quarters = |e: f64| {
        Polyline::new(
            vec![
                Vertex::arc(v(1.0 + e, 0.0), q),
                Vertex::arc(v(0.0, 1.0), q),
                Vertex::arc(v(-1.0, 0.0), q),
                Vertex::arc(v(0.0, -1.0), q),
            ],
            true,
        )
        .unwrap()
    };
    assert_eq!(circles_of(&[quarters(0.0)]), [0]);
    assert_eq!(circles_of(&[quarters(1e-9)]), [0]);
    assert!(circles_of(&[quarters(0.01)]).is_empty());
}

/// An ellipse (as the importers give one: chords, or arcs on different centres) is not a circle.
#[test]
fn an_ellipse_is_not_a_circle() {
    let chords: Vec<Vertex> = (0..64)
        .map(|k| {
            let t = f64::from(k) * std::f64::consts::TAU / 64.0;
            Vertex::line(v(2.0 * m::cos(t), m::sin(t)))
        })
        .collect();
    let flattened = Polyline::new(chords, true).unwrap();
    // Four arcs through the axis ends: two on one centre, two on another.
    let arcs = Polyline::new(
        vec![
            Vertex::arc(v(2.0, 0.0), 0.3),
            Vertex::arc(v(0.0, 1.0), 0.6),
            Vertex::arc(v(-2.0, 0.0), 0.3),
            Vertex::arc(v(0.0, -1.0), 0.6),
        ],
        true,
    )
    .unwrap();
    assert!(circles_of(&[flattened, arcs]).is_empty());
}

#[test]
fn an_open_arc_is_not_a_circle() {
    // Three quarters of a circle, and the full turn of two half arcs left open.
    let q = m::tan(3.0 * std::f64::consts::PI / 8.0);
    let three_quarters = Polyline::new(
        vec![Vertex::arc(v(1.0, 0.0), q), Vertex::line(v(0.0, -1.0))],
        false,
    )
    .unwrap();
    let open = Polyline::new(
        vec![
            Vertex::arc(v(3.0, 0.0), 1.0),
            Vertex::arc(v(1.0, 0.0), 1.0),
            Vertex::line(v(3.0, 0.0)),
        ],
        false,
    )
    .unwrap();
    assert!(circles_of(&[three_quarters, open]).is_empty());
}

/// The indices are those of `curve_lines`: the drill corpus's twelve holes are circles, its
/// outline is not.
#[test]
fn view_scene_lists_a_drawings_circles() {
    let read = |f: &str| std::fs::read(format!("../../corpus/09-drill-grid/{f}")).unwrap();
    let files = [
        ("c/job.json", read("job.json")),
        ("c/part.dxf", read("part.dxf")),
    ];
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "path": "c/job.json" }))
        .unwrap();
    let part = &v["value"]["parts"][0];
    let n = part["curve_lines"].as_array().unwrap().len();
    assert_eq!(n, 13);
    let circles: Vec<usize> = part["curve_circles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i.as_u64().unwrap() as usize)
        .collect();
    assert_eq!(circles.len(), 12);
    assert!(circles.windows(2).all(|w| w[0] < w[1]) && circles.iter().all(|&i| i < n));
    // M2l.15: each circle's diameter, in the same order: the drawing's are Ø 6.5 mm.
    assert_eq!(part["curve_circle_diameters"], json!(vec![6.5; 12]));
}

/// A drawing of a rectangle has no circles: the list is there, empty.
#[test]
fn view_scene_lists_no_circles_of_a_rectangle() {
    let read = |f: &str| std::fs::read(format!("../../corpus/07-pocket-rect/{f}")).unwrap();
    let files = [
        ("c/job.json", read("job.json")),
        ("c/part.dxf", read("part.dxf")),
    ];
    let r = Registry::new();
    let mut ctx = ctx_with(&files);
    let v = r
        .invoke(&mut ctx, "view.scene", json!({ "path": "c/job.json" }))
        .unwrap();
    assert_eq!(v["value"]["parts"][0]["curve_circles"], json!([]));
    assert_eq!(v["value"]["parts"][0]["curve_circle_diameters"], json!([]));
}

/// The faces' kinds of a rotary setup's operation are read along +Z of its frame only where it
/// machines along it (M6.16): at an index angle or with the fixed axis +Z; never for a tool axis
/// that turns while it cuts or points another way (rule 7).
#[test]
fn only_an_operation_along_its_frames_z_has_face_kinds() {
    use super::machines_along_frame_z as along;
    use pathcraft_job::ToolAxis;
    let indexed = ToolAxis::Indexed {
        joints: [("A".to_owned(), 90.0)].into(),
    };
    assert!(along(&indexed));
    assert!(along(&ToolAxis::Fixed([0.0, 0.0, 1.0])));
    assert!(!along(&ToolAxis::Fixed([0.0, -1.0, 0.0])));
    assert!(!along(&ToolAxis::Wrapped {
        joint: "A".into(),
        radius: None,
    }));
    assert!(!along(&ToolAxis::Simultaneous {
        policy: "lead".into()
    }));
}

/// The `face_kinds` info of a rotary setup (M6.16): without `op` it says why; for an
/// operation at an index angle there is none (the kinds are read); for an operation whose tool
/// axis turns while it cuts it names the operation. The job validator refuses such operations
/// before `view.scene` reads the scene, so this is the one place the info for them is tested.
#[test]
fn the_face_kinds_info_names_why_they_are_left_out() {
    use super::face_kinds_left_out as why;
    let op = |axis: serde_json::Value| -> pathcraft_job::Operation {
        serde_json::from_value(json!({
            "id": "o", "tool": "t", "tool_axis": axis, "kind": { "facing": {} },
            "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 }
        }))
        .unwrap()
    };
    assert!(why(None).unwrap().contains("without `op`"));
    assert_eq!(
        why(Some(&op(json!({ "indexed": { "joints": { "A": 90 } } })))),
        None
    );
    let wrapped = why(Some(&op(json!({ "wrapped": { "joint": "A" } })))).unwrap();
    assert!(wrapped.contains("operation `o`"), "{wrapped}");
    assert!(why(Some(&op(json!({ "simultaneous": { "policy": "lead" } })))).is_some());
}
