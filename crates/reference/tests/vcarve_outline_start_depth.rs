//! Issue #529: a flat-bottom V-carving with a start depth whose outer outline is not a
//! rectangle. Above the start plane the walls grow outside the outline, and where they meet
//! the outline's slanted edges the derived surface has nearly vertical cell edges. A corner on
//! such an edge was not found when the edge's end lay on a grid column's boundary (`terrain`),
//! so the two sides of the edge did not match and the reference refused the part ("gap …
//! faces touching at a point?").
//!
//! Each drawing here is derived into a closed solid that removes more than the same job with
//! no start depth: the reproducer of the issue, its controls, another outline with concave and
//! convex corners, and the issue's drawing turned through a sweep of angles.

use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_job::Job;
use pathcraft_mesh::Mesh;
use pathcraft_reference::PartView;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The issue's job: a 60° V-bit, flat bottom 2.5 mm below the top, the given start depth, on
/// a 12 mm thick stock of `w` × `h` mm.
fn job(start_depth: f64, w: f64, h: f64) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "plug" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "v60",
            "tool": {{
                "number": 1, "name": "60 degree V-bit", "cutter": {{ "kind": "vbit", "d": 12, "angle": 60, "tip_d": 0 }},
                "flute_length": 12, "shank_d": 6.35, "stickout": 25, "gauge_length": 65,
                "flutes": 2, "center_cutting": true
            }}
        }}],
        "parts": [{{
            "id": "p",
            "source": {{ "path": "drawing.dxf", "sha256": "{}", "format": "dxf" }}
        }}],
        "setups": [{{
            "id": "top",
            "stock": {{
                "shape": {{ "box": {{ "min": [0, 0, -12], "max": [{w}, {h}, 0] }} }},
                "material": {{ "wood": {{ "kind": "maple" }} }}
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "v", "tool": "v60", "kind": {{ "vcarve": {{ "flat_bottom": true, "start_depth": {start_depth} }} }},
                "heights": {{ "bottom": -2.5 }},
                "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 200 }}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn ring(pts: &[(f64, f64)]) -> Polyline {
    let v: Vec<Vertex> = pts
        .iter()
        .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
        .collect();
    Polyline::new(v, true).unwrap()
}

/// The issue's outer 12-gon: the design grown by a margin, with slanted edges and concave and
/// convex corners.
const OUTER: [(f64, f64); 12] = [
    (11.211145618000169, 16.894427190999917),
    (9.0, 14.0),
    (9.0, 8.0),
    (12.0, 5.0),
    (28.0, 5.0),
    (31.0, 8.0),
    (31.0, 14.0),
    (28.995186515283528, 16.830124343522353),
    (28.84604989415154, 17.948683298050515),
    (26.84604989415154, 23.948683298050515),
    (22.658359213500127, 25.683281572999746),
    (12.658359213500127, 20.683281572999746),
];
const BAR: [(f64, f64); 4] = [(28.0, 14.0), (12.0, 14.0), (12.0, 8.0), (28.0, 8.0)];
const TRIANGLE: [(f64, f64); 3] = [(24.0, 23.0), (14.0, 18.0), (26.0, 17.0)];

/// The issue's drawing: the bar, the triangle and the outer 12-gon, in the issue's order.
fn issue_drawing() -> Vec<Vec<(f64, f64)>> {
    vec![BAR.to_vec(), TRIANGLE.to_vec(), OUTER.to_vec()]
}

/// The design inside a plain rectangle: the issue's control.
fn rectangle_drawing() -> Vec<Vec<(f64, f64)>> {
    vec![
        BAR.to_vec(),
        TRIANGLE.to_vec(),
        vec![(9.0, 5.0), (31.0, 5.0), (31.0, 26.0), (9.0, 26.0)],
    ]
}

/// Another outline: an arrow with slanted flanks (convex tips, concave notches), around a
/// slanted hole.
fn arrow_drawing() -> Vec<Vec<(f64, f64)>> {
    vec![
        vec![
            (6.0, 12.0),
            (17.5, 4.25),
            (16.25, 9.0),
            (33.0, 7.5),
            (34.5, 15.0),
            (33.25, 23.5),
            (16.75, 21.0),
            (18.0, 25.75),
        ],
        vec![(20.0, 12.0), (28.5, 11.25), (27.75, 18.5), (21.0, 17.0)],
    ]
}

/// The rings turned by `deg` degrees about (cx, cy) and moved by (dx, dy).
fn turned(
    rings: &[Vec<(f64, f64)>],
    deg: f64,
    (cx, cy): (f64, f64),
    (dx, dy): (f64, f64),
) -> Vec<Vec<(f64, f64)>> {
    let r = deg * pathcraft_geom::m::PI / 180.0;
    let (s, c) = (pathcraft_geom::m::sin(r), pathcraft_geom::m::cos(r));
    rings
        .iter()
        .map(|r| {
            r.iter()
                .map(|&(x, y)| {
                    let (u, v) = (x - cx, y - cy);
                    (cx + c * u - s * v + dx, cy + s * u + c * v + dy)
                })
                .collect()
        })
        .collect()
}

/// The part derived from the job with `start_depth` on a `w` × `h` stock.
fn derive(rings: &[Vec<(f64, f64)>], start_depth: f64, w: f64, h: f64) -> Result<Mesh, String> {
    let curves: Vec<Polyline> = rings.iter().map(|r| ring(r)).collect();
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves.as_slice()),
            top: 0.0,
            solid: None,
        })
    };
    let j = job(start_depth, w, h);
    let cuts = pathcraft_reference::setup_cuts(&j, 0, &view).map_err(|e| format!("{e:?}"))?;
    let stock = Aabb3 {
        min: Vec3::new(0.0, 0.0, -12.0),
        max: Vec3::new(w, h, 0.0),
    };
    pathcraft_reference::derive::derived_part(stock, &cuts)
}

fn volume(mesh: &Mesh) -> f64 {
    assert_eq!(pathcraft_oracle::solid::first_open_edge(mesh), None);
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

/// The drawing derives with the start depth into a closed solid inside the stock, which
/// removes more than the same job with no start depth (whose walls meet the outline at the
/// top).
fn derives(rings: &[Vec<(f64, f64)>], start_depth: f64, w: f64, h: f64, what: &str) {
    let stock = w * h * 12.0;
    let with = derive(rings, start_depth, w, h)
        .unwrap_or_else(|e| panic!("{what}, start depth {start_depth}: {e}"));
    let without = derive(rings, 0.0, w, h).unwrap_or_else(|e| panic!("{what}, start depth 0: {e}"));
    let (vw, v0) = (volume(&with), volume(&without));
    assert!(v0 < stock && vw < v0, "{what}: {vw} {v0} {stock}");
}

#[test]
fn the_issue_drawing_derives_with_its_start_depth() {
    // Refused before the fix: "the derived part has a gap near (15, 20)".
    derives(&issue_drawing(), 1.5, 40.0, 30.0, "issue #529");
}

#[test]
fn the_issue_controls_still_derive() {
    derives(&rectangle_drawing(), 1.5, 40.0, 30.0, "rectangle");
    assert!(derive(&issue_drawing(), 0.0, 40.0, 30.0).is_ok());
}

#[test]
fn an_arrow_with_concave_and_convex_corners_derives_with_a_start_depth() {
    for start_depth in [0.5, 1.0, 1.5] {
        derives(&arrow_drawing(), start_depth, 40.0, 30.0, "arrow");
    }
}

#[test]
fn the_issue_drawing_turned_through_a_sweep_of_angles_derives() {
    // Turned about its middle on a larger stock, so every edge takes many slopes, nearly
    // vertical ones among them.
    for k in 0..24 {
        let deg = 7.5 * k as f64;
        let rings = turned(&issue_drawing(), deg, (20.0, 15.0), (10.0, 10.0));
        derives(&rings, 1.5, 50.0, 50.0, &format!("issue drawing at {deg}°"));
    }
}
