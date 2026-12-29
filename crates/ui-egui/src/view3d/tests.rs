use super::buffers::CLASS_STOCK;
use super::buffers::LINE_VERTEX_BYTES;
use super::buffers::MESH_VERTEX_BYTES;
use super::scene::Bounds;
use super::scene::PathPoint;
use super::scene::Toolpath;
use super::*;
use crate::view3d::camera::StandardView;
use pathcraft_engine::base64;
use pathcraft_engine::preview::ARC_FLAG;
use serde_json::json;

fn f32_b64(values: &[f32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    base64::encode(&bytes)
}

fn u32_b64(values: &[u32]) -> String {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    base64::encode(&bytes)
}

/// A `view.scene` value: a 10 mm cube, a two-chord drawing, stock, and a four-segment path.
fn value() -> Value {
    let cube: Vec<f32> = (0..8)
        .flat_map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 1 { 10.0 } else { 0.0 }))
        .collect();
    let tris = [
        0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0, 6, 2,
        1, 3, 7, 1, 7, 5,
    ];
    let mut pts = Vec::new();
    for p in [
        [0.0, 0.0, 15.0],
        [5.0, 5.0, 15.0],
        [5.0, 5.0, 9.0],
        [8.0, 5.0, 9.0],
        [5.0, 5.0, 15.0],
    ] {
        pts.extend(p);
        pts.extend([0.0, 0.0, 1.0]);
    }
    json!({
        "setup": "top",
        "frame": "workpiece",
        "wcs_origin": [0.0, 0.0, 10.0],
        "stock": { "min": [-1.0, -1.0, 0.0], "max": [11.0, 11.0, 10.0] },
        "parts": [
            {
                "id": "cube", "kind": "solid",
                "bbox": { "min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 10.0] },
                "vertices_f32": f32_b64(&cube), "triangles_u32": u32_b64(&tris), "triangles": 12
            },
            {
                "id": "outline", "kind": "drawing",
                "bbox": { "min": [0.0, 0.0, 10.0], "max": [10.0, 10.0, 10.0] },
                "lines_f32": f32_b64(&[0.0, 0.0, 10.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0, 10.0, 10.0, 10.0]),
                "lines": 2,
                "curve_lines": [1, 1],
                "curve_circles": [1],
                "curve_circle_diameters": [4.0]
            }
        ],
        "toolpath": {
            "setup": "top",
            "segments": 4,
            "points_f32": f32_b64(&pts),
            "classes_u8": base64::encode(&[0, 2, 1 | ARC_FLAG, 0]),
            "classes": [
                { "class": "rapid", "id": 0, "segments": 2, "length": 10.0 },
                { "class": "cut", "id": 1, "segments": 1, "length": 3.0 },
                { "class": "plunge", "id": 2, "segments": 1, "length": 6.0 }
            ],
            "blocks": [{ "op": "op-1", "first": 0, "count": 4 }],
            "bbox": { "min": [0.0, 0.0, 9.0], "max": [8.0, 5.0, 15.0] },
            "tolerance": 0.01,
            "gcode": {
                "lines_u32": u32_b64(&[9, 10, 11, 0]),
                "files": [{ "first": 0, "file": 0, "name": "1.T1" }, { "first": 2, "file": 1 }]
            }
        }
    })
}

#[test]
fn a_scene_decodes_with_every_part() {
    let s = Scene::from_value(&value()).unwrap();
    assert_eq!(s.setup, "top");
    assert_eq!(s.frame, Frame::Workpiece);
    assert_eq!(s.solids[0].vertices.len(), 8);
    assert_eq!(s.solids[0].triangles.len(), 12);
    assert_eq!(s.drawings[0].lines.len(), 2);
    let t = s.toolpath.as_ref().unwrap();
    assert_eq!(t.segments(), 4);
    assert_eq!(t.points[2].tip, [5.0, 5.0, 9.0]);
    assert_eq!(t.points[2].axis, [0.0, 0.0, 1.0]);
    assert_eq!(t.totals[1].class, MoveClass::Cut);
    assert_eq!(t.blocks[0].op, "op-1");
    // M2b.6: which chords make which curve, and each segment's G-code line.
    let d = &s.drawings[0];
    assert_eq!(d.curves, [1, 1]);
    assert_eq!(
        (d.curve_of(0), d.curve_of(1), d.curve_of(2)),
        (Some(0), Some(1), None)
    );
    assert_eq!(d.chords_of(1), Some(1..2));
    assert_eq!(d.chords_of(2), None);
    // M2c.12: which curves are full circles.
    assert_eq!(d.circles, [1]);
    // M2l.15: their diameters, and the circles of one diameter: within the import's measure
    // of one value (the engine's CIRCLE_DIAMETER_TOL), at the limit and not past it.
    assert_eq!(d.diameters, [4.0]);
    assert_eq!((d.diameter(1), d.diameter(0)), (Some(4.0), None));
    assert_eq!(d.circles_of_diameter(4.0), [1]);
    assert_eq!(d.circles_of_diameter(4.0 + 1e-7), [1]);
    let tol = pathcraft_engine::commands::view::CIRCLE_DIAMETER_TOL;
    assert_eq!(d.circles_of_diameter(4.0 + 0.9 * tol), [1]);
    assert_eq!(d.circles_of_diameter(4.0 - 0.9 * tol), [1]);
    assert!(d.circles_of_diameter(4.0 + 1.1 * tol).is_empty());
    assert!(d.circles_of_diameter(4.0 - 1.1 * tol).is_empty());
    assert!(d.circles_of_diameter(f64::NAN).is_empty());
    assert!(d.circles_of_diameter(4.1).is_empty());
    assert!(!d.is_circle(0) && d.is_circle(1) && !d.is_circle(2));
    assert_eq!(t.line_of(0), Some((0, 9)));
    assert_eq!(t.line_of(2), Some((1, 11)));
    // The files' names where the scene gives them (`job.run`'s), none made up for the rest.
    assert_eq!((t.file_name(0), t.file_name(1)), (Some("1.T1"), None));
    assert_eq!(t.line_of(3), None, "line 0 is none");
    assert_eq!(t.line_of(4), None);
    assert_eq!(t.op_of(3), Some("op-1"));
    assert_eq!(t.op_of(4), None);
    let b = s.bounds().unwrap();
    assert_eq!(b.min, [-1.0, -1.0, 0.0]);
    assert_eq!(b.max, [11.0, 11.0, 15.0]);
}

/// Every way the data can be wrong is an error with its place, never a panic (rule 3).
#[test]
fn bad_scene_data_is_rejected() {
    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "points_f32",
            Box::new(|v| {
                let mut pts = vec![0.0f32; 30];
                pts[7] = f32::NAN;
                v["toolpath"]["points_f32"] = json!(f32_b64(&pts));
            }),
        ),
        (
            "points_f32",
            Box::new(|v| {
                v["toolpath"]["points_f32"] = json!(f32_b64(&[f32::INFINITY; 30]));
            }),
        ),
        (
            "vertices_f32",
            Box::new(|v| v["parts"][0]["vertices_f32"] = json!(f32_b64(&[f32::NAN; 24]))),
        ),
        (
            "lines_f32",
            Box::new(|v| v["parts"][1]["lines_f32"] = json!(f32_b64(&[0.0; 9]))),
        ),
        (
            "triangles_u32",
            Box::new(|v| v["parts"][0]["triangles_u32"] = json!(u32_b64(&[0, 1, 8]))),
        ),
        (
            "triangles_u32",
            Box::new(|v| v["parts"][0]["triangles_u32"] = json!("not base64!")),
        ),
        (
            "points_f32",
            Box::new(|v| v["toolpath"]["points_f32"] = json!(f32_b64(&[0.0; 24]))),
        ),
        (
            "classes_u8",
            Box::new(|v| v["toolpath"]["classes_u8"] = json!(base64::encode(&[0, 1, 2]))),
        ),
        (
            "classes_u8",
            Box::new(|v| v["toolpath"]["classes_u8"] = json!(base64::encode(&[0, 1, 2, 15]))),
        ),
        (
            "segments",
            Box::new(|v| v["toolpath"]["segments"] = json!(u64::MAX)),
        ),
        (
            "blocks/0",
            Box::new(|v| v["toolpath"]["blocks"][0]["count"] = json!(usize::MAX)),
        ),
        (
            "stock",
            Box::new(|v| v["stock"]["min"] = json!([0.0, "x", 0.0])),
        ),
        (
            "stock",
            Box::new(|v| v["stock"]["min"] = json!([20.0, 0.0, 0.0])),
        ),
        // M2b.6: the curves of a drawing and the G-code lines of the segments.
        (
            "curve_lines",
            Box::new(|v| v["parts"][1]["curve_lines"] = json!([1, 5])),
        ),
        (
            "curve_lines/1",
            Box::new(|v| v["parts"][1]["curve_lines"] = json!([1, -1])),
        ),
        (
            "curve_lines",
            Box::new(|v| v["parts"][1]["curve_lines"] = json!({ "0": 2 })),
        ),
        // M2c.12: a drawing's circles are its curves, ascending.
        (
            "curve_circles/0",
            Box::new(|v| v["parts"][1]["curve_circles"] = json!([2])),
        ),
        (
            "curve_circles/1",
            Box::new(|v| v["parts"][1]["curve_circles"] = json!([1, 0])),
        ),
        (
            "curve_circles/0",
            Box::new(|v| v["parts"][1]["curve_circles"] = json!([-1])),
        ),
        (
            "curve_circles",
            Box::new(|v| v["parts"][1]["curve_circles"] = json!([0, 1, 1])),
        ),
        (
            "curve_circles",
            Box::new(|v| v["parts"][1]["curve_circles"] = json!("0")),
        ),
        // M2l.15: one positive diameter per circle.
        (
            "curve_circle_diameters",
            Box::new(|v| v["parts"][1]["curve_circle_diameters"] = json!([4.0, 2.0])),
        ),
        (
            "curve_circle_diameters/0",
            Box::new(|v| v["parts"][1]["curve_circle_diameters"] = json!([0.0])),
        ),
        (
            "curve_circle_diameters/0",
            Box::new(|v| v["parts"][1]["curve_circle_diameters"] = json!(["4"])),
        ),
        (
            "curve_circle_diameters",
            Box::new(|v| v["parts"][1]["curve_circle_diameters"] = json!(4.0)),
        ),
        (
            "lines_u32",
            Box::new(|v| {
                v["toolpath"]["gcode"] = json!({ "lines_u32": u32_b64(&[1, 2, 3]), "files": [] });
            }),
        ),
        (
            "lines_u32",
            Box::new(|v| v["toolpath"]["gcode"] = json!({ "lines_u32": "%%", "files": [] })),
        ),
        (
            "files/1",
            Box::new(|v| {
                v["toolpath"]["gcode"] = json!({
                    "lines_u32": u32_b64(&[1, 2, 3, 4]),
                    "files": [{ "first": 2, "file": 0 }, { "first": 1, "file": 1 }],
                });
            }),
        ),
        (
            "files/0",
            Box::new(|v| {
                v["toolpath"]["gcode"] = json!({
                    "lines_u32": u32_b64(&[1, 2, 3, 4]),
                    "files": [{ "first": 4, "file": 0 }],
                });
            }),
        ),
        ("frame", Box::new(|v| v["frame"] = json!("machine"))),
        ("kind", Box::new(|v| v["parts"][0]["kind"] = json!("cloud"))),
        ("parts", Box::new(|v| v["parts"] = json!(7))),
    ];
    for (want, edit) in cases {
        let mut v = value();
        edit(&mut v);
        let e = Scene::from_value(&v).unwrap_err();
        assert!(e.contains(want), "{want}: {e}");
    }
    for garbage in [
        json!(null),
        json!([]),
        json!(1),
        json!({}),
        json!({ "frame": 1 }),
    ] {
        assert!(Scene::from_value(&garbage).is_err());
    }
}

#[test]
fn buffers_hold_every_vertex_and_index() {
    let s = Scene::from_value(&value()).unwrap();
    let b = buffers::build(&s).unwrap();
    // Origin at the centre of everything.
    assert_eq!(b.origin, [5.0, 5.0, 7.5]);
    assert_eq!(b.bounds.max, [11.0, 11.0, 15.0]);
    assert_eq!(b.mesh_vertices, 36);
    assert_eq!(b.mesh.len(), 36 * MESH_VERTEX_BYTES);
    // 5 path points + 2 × 2 drawing points + 12 × 2 stock points.
    assert_eq!(b.line_vertices, 5 + 4 + 24);
    assert_eq!(b.lines.len(), 33 * LINE_VERTEX_BYTES);
    assert_eq!(b.line_index_count, (4 + 2 + 12) * 2);
    assert_eq!(b.line_indices.len(), 36 * 4);
    assert_eq!(&b.segments_by_class[..3], &[2, 1, 1]);
    let f = |at: usize| f32::from_le_bytes(b.lines[at..at + 4].try_into().unwrap());
    let u = |at: usize| u32::from_le_bytes(b.lines[at..at + 4].try_into().unwrap());
    // The first path point, relative to the origin, with the first segment's class and its
    // operation's slot (op-1, the first: slot 1; M2b.21).
    assert_eq!([f(0), f(4), f(8)], [-5.0, -5.0, 7.5]);
    assert_eq!(buffers::split_code(u(12)), (0, 1));
    // The third vertex starts the arc chord: its class has the arc flag removed.
    assert_eq!(buffers::split_code(u(2 * 16 + 12)), (1, 1));
    // The last vertex is a stock corner, of no operation.
    assert_eq!(u(32 * 16 + 12), CLASS_STOCK);
    assert_eq!(
        b.ops,
        [buffers::OpSegments {
            op: "op-1".into(),
            segments: 4
        }]
    );
    // Indices: the chain, then pairs.
    let idx: Vec<u32> = b
        .line_indices
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    assert_eq!(&idx[..8], &[0, 1, 1, 2, 2, 3, 3, 4]);
    assert_eq!(&idx[8..12], &[5, 6, 7, 8]);
    assert!(idx.iter().all(|&i| i < b.line_vertices));
    // Face normals are unit length and point out of the cube for the bottom face.
    let m = |at: usize| f32::from_le_bytes(b.mesh[at..at + 4].try_into().unwrap());
    let n = [m(12), m(16), m(20)];
    assert_eq!(n, [0.0, 0.0, -1.0]);
}

/// Each solid's run of mesh vertices (M2g.6), which the shader tints for the selected and the
/// hovered part: the runs follow each other in scene order and cover the mesh.
#[test]
fn each_solid_has_its_run_of_mesh_vertices() {
    let mut v = value();
    let first = v["parts"][0].clone();
    let mut second = first.clone();
    second["id"] = json!("lid");
    v["parts"] = json!([first, v["parts"][1].clone(), second]);
    let b = buffers::build(&Scene::from_value(&v).unwrap()).unwrap();
    assert_eq!(b.mesh_vertices, 72);
    assert_eq!(
        b.solids,
        [
            buffers::SolidRange {
                id: "cube".into(),
                start: 0,
                end: 36
            },
            buffers::SolidRange {
                id: "lid".into(),
                start: 36,
                end: 72
            }
        ]
    );
    assert_eq!(b.solid_range(Some("lid")), [36, 72]);
    // A drawing, an unknown id and none have no run.
    assert_eq!(b.solid_range(Some("outline")), [0, 0]);
    assert_eq!(b.solid_range(Some("nope")), [0, 0]);
    assert_eq!(b.solid_range(None), [0, 0]);
}

#[test]
fn an_empty_scene_is_an_error_not_a_panic() {
    let s = Scene {
        setup: "s".into(),
        frame: Frame::Job,
        wcs_origin: None,
        instances: vec![],
        operation: None,
        rotary: None,
        stock: None,
        solids: vec![],
        drawings: vec![],
        toolpath: None,
    };
    assert!(buffers::build(&s).is_err());
}

#[test]
fn colours_and_the_visibility_mask() {
    let p = buffers::palette();
    // Every move class has its own colour, and rapids stand out from cuts.
    for a in MoveClass::ALL {
        for b in MoveClass::ALL {
            if a != b {
                assert_ne!(p[a.id() as usize], p[b.id() as usize], "{a:?} {b:?}");
            }
        }
    }
    let all = buffers::visible_mask(&[], true, true);
    assert_eq!(all & 0x1ff, 0x1ff);
    assert_ne!(all & 1 << CLASS_STOCK, 0);
    let no_rapids = buffers::visible_mask(&[MoveClass::Rapid], false, true);
    assert_eq!(no_rapids & 1, 0);
    assert_eq!(no_rapids & 1 << CLASS_STOCK, 0);
    assert_ne!(no_rapids & 2, 0);
}

/// One million segments (the M2.4 target) build into buffers of the expected size; the
/// benchmark (`examples/view3d_bench.rs`) measures how long it takes.
#[test]
fn a_million_segments_build() {
    let n = 1_000_000usize;
    let scene = synthetic(n);
    let b = buffers::build(&scene).unwrap();
    assert_eq!(b.line_vertices as usize, n + 1 + 24);
    assert_eq!(b.line_index_count as usize, (n + 12) * 2);
    assert_eq!(b.lines.len(), (n + 1 + 24) * LINE_VERTEX_BYTES);
    assert_eq!(b.segments_by_class.iter().sum::<u64>(), n as u64);
    assert!(b.bounds.radius() > 100.0);
}

/// M2b.6: a pick over a million segments finds the one under the pointer (the scan the hover
/// highlight runs when the pointer moves).
#[test]
fn a_pick_over_a_million_segments_finds_the_segment() {
    let n = 1_000_000usize;
    let mut s = pick::PickScene::new(synthetic(n));
    let mut c = Camera::default();
    c.set_view(StandardView::Top);
    c.fit(
        &Bounds {
            min: [0.0, 0.0, -10.0],
            max: [300.0, 200.0, 0.0],
        },
        1.5,
    );
    // Segment 500 500 runs along x on row 500 (y 100), between x 150 and 150.3.
    let p = [150.15, 100.0, -0.3];
    let [x, y, _] = c.project(p, 1.5);
    let filter = pick::PickFilter {
        solids: true,
        kinds: super::filter::PickKinds::all(),
        hidden: &[],
        only_op: None,
        off_ops: &[],
        hidden_parts: &[],
        playback: None,
    };
    let got = s.pick(&c, 1.5, [x, y], 0.05, filter);
    let Some(pick::Picked::Segment(seg)) = got else {
        panic!("{got:?}");
    };
    assert_eq!(seg.index, 500_500, "{seg:?}");
}

/// The culling boxes only skip what cannot be within the radius: picks with them equal picks
/// over every line, from every standard view and an orbit, at random pointer positions.
#[test]
fn culling_never_changes_a_pick() {
    let scene = synthetic(60_000);
    let tips: Vec<[f64; 3]> = scene
        .toolpath
        .as_ref()
        .unwrap()
        .points
        .iter()
        .map(|p| p.tip.map(f64::from))
        .collect();
    let mut fast = pick::PickScene::new(scene.clone());
    let mut full = pick::PickScene::new(scene).without_culling();
    let mut seed = 0x0123_4567_89ab_cdefu64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let filter = pick::PickFilter {
        solids: true,
        kinds: super::filter::PickKinds::all(),
        hidden: &[MoveClass::Plunge],
        only_op: None,
        off_ops: &[],
        hidden_parts: &[],
        playback: None,
    };
    let mut found = 0;
    for v in StandardView::ALL {
        let mut c = Camera::default();
        c.set_view(v);
        c.fit(
            &Bounds {
                min: [0.0, 0.0, -10.0],
                max: [300.0, 200.0, 0.0],
            },
            1.5,
        );
        if v == StandardView::Iso {
            c.orbit(40.0, 25.0);
        }
        for k in 0..80 {
            // Near the path mostly (a point of it, moved by up to 1 mm), anywhere sometimes.
            let ndc = if k % 5 == 0 {
                [rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0]
            } else {
                let q = tips[(rnd() * tips.len() as f64) as usize % tips.len()];
                let [x, y, _] = c.project([q[0] + rnd() - 0.5, q[1] + rnd() - 0.5, q[2]], 1.5);
                [x, y]
            };
            let tol = rnd() * 0.5;
            let a = fast.pick(&c, 1.5, ndc, tol, filter);
            assert_eq!(
                a,
                full.pick(&c, 1.5, ndc, tol, filter),
                "{v:?} {ndc:?} {tol}"
            );
            found += usize::from(a.is_some());
        }
    }
    assert!(found > 150, "{found}");
}

/// A zigzag of `n` segments over a 300 × 200 mm area, in runs of 50 segments per move class.
pub(crate) fn synthetic(n: usize) -> Scene {
    let mut points = Vec::with_capacity(n + 1);
    let mut classes = Vec::with_capacity(n);
    let row = 1000usize;
    for i in 0..=n {
        let (r, c) = (i / row, i % row);
        let x = if r % 2 == 0 { c } else { row - c } as f32 * 0.3;
        points.push(PathPoint {
            tip: [x, (r as f32 * 0.2) % 200.0, -((i % 7) as f32) * 0.1],
            axis: [0.0, 0.0, 1.0],
        });
        if i < n {
            classes.push(((i / 50) % 7) as u8);
        }
    }
    Scene {
        instances: vec![],
        operation: None,
        rotary: None,
        setup: "top".into(),
        frame: Frame::Workpiece,
        wcs_origin: None,
        stock: Some(Bounds {
            min: [0.0, 0.0, -10.0],
            max: [300.0, 200.0, 0.0],
        }),
        solids: vec![],
        drawings: vec![],
        toolpath: Some(Toolpath {
            points,
            classes,
            totals: vec![],
            blocks: vec![],
            lines: vec![],
            line_files: vec![],
            file_names: Default::default(),
        }),
    }
}

#[test]
fn the_view_follows_the_command_result() {
    let mut v = View3d::new();
    assert!(matches!(v.state(), ViewState::NoJob));
    v.load(Err(CommandError::new(code::NO_OPEN_JOB, "no job")));
    assert!(matches!(v.state(), ViewState::NoJob));
    v.load(Err(CommandError::new("io", "cannot read part.stl")));
    assert!(matches!(v.state(), ViewState::Failed(e) if e == "io: cannot read part.stl"));
    v.load(Ok(json!({
        "value": value(),
        "diagnostics": [
            { "severity": "info", "code": "bounding_box", "message": "10 x 10 x 10 mm" },
            { "severity": "info", "code": "no_toolpath", "message": "no toolpath yet" },
            { "severity": "warning", "code": "units", "message": "inches assumed" }
        ]
    })));
    let ViewState::Ready(l) = v.state() else {
        panic!("{:?}", v.state());
    };
    assert_eq!(
        (l.segments, l.solids, l.drawings, l.has_stock),
        (4, 1, 1, true)
    );
    // That there is no toolpath is the empty state's to say (M2b.10); the rest is listed.
    assert_eq!(v.notes(), ["warning: inches assumed"]);
    // The camera was fitted: every stock corner is in view.
    let c = *v.camera();
    for p in [[-1.0, -1.0, 0.0], [11.0, 11.0, 15.0]] {
        let [x, y, _] = c.project(p, 1.5);
        assert!(x.abs() <= 1.0 && y.abs() <= 1.0);
    }
    // A reload of the same setup keeps the camera where the user put it.
    v.camera_mut().orbit(40.0, 10.0);
    let moved = *v.camera();
    v.load(Ok(json!({ "value": value(), "diagnostics": [] })));
    assert_eq!(v.camera().yaw, moved.yaw);
    // A result that does not decode is shown, not drawn.
    let mut bad = value();
    bad["toolpath"]["classes_u8"] = json!("@@@@");
    v.load(Ok(json!({ "value": bad, "diagnostics": [] })));
    assert!(matches!(v.state(), ViewState::Failed(e) if e.contains("classes_u8")));
    v.load(Ok(json!({})));
    assert!(matches!(v.state(), ViewState::Failed(_)));
    v.set_hidden(MoveClass::Rapid, true);
    assert!(v.is_hidden(MoveClass::Rapid));
    assert_eq!(v.visible_mask() & 1, 0);
    v.set_hidden(MoveClass::Rapid, false);
    assert!(!v.is_hidden(MoveClass::Rapid));
}

/// The levels of detail cover the whole chain, never merge two classes, and keep every dropped
/// point within the level's tolerance; the view picks one only while it is under half a pixel.
#[test]
fn levels_of_detail_stay_within_their_tolerance() {
    let n = 60_000;
    let scene = synthetic(n);
    let t = scene.toolpath.as_ref().unwrap();
    let b = buffers::build(&scene).unwrap();
    assert!(!b.lods.is_empty());
    let pt = |i: u32| t.points[i as usize].tip.map(f64::from);
    for (k, l) in b.lods.iter().enumerate() {
        let idx: Vec<u32> = l
            .indices
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(idx.len() as u32, l.count);
        // The toolpath pairs chain from 0 to n, then the 12 stock edges follow as in full.
        let path = &idx[..idx.len() - 24];
        assert_eq!(
            &idx[idx.len() - 24..],
            &b.line_indices[b.line_indices.len() - 96..]
                .chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect::<Vec<_>>()[..]
        );
        assert_eq!(path[0], 0);
        assert_eq!(*path.last().unwrap() as usize, n);
        assert!(path.len() < n * 2 * 7 / 10, "{k}: {}", path.len());
        for w in path.chunks(2) {
            let (a, z) = (w[0], w[1]);
            let class = t.classes[a as usize];
            for i in a..z {
                assert_eq!(t.classes[i as usize], class, "{k}: {a}..{z}");
                // Distance of point i from the chord a–z.
                let (pa, pz, p) = (pt(a), pt(z), pt(i));
                let ab = [0, 1, 2].map(|j| pz[j] - pa[j]);
                let ap = [0, 1, 2].map(|j| p[j] - pa[j]);
                let len2: f64 = ab.iter().map(|x| x * x).sum();
                let s = if len2 > 0.0 {
                    (ab.iter().zip(&ap).map(|(x, y)| x * y).sum::<f64>() / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d: f64 = (0..3)
                    .map(|j| (ap[j] - ab[j] * s) * (ap[j] - ab[j] * s))
                    .sum::<f64>()
                    .sqrt();
                assert!(
                    d <= l.tolerance + 1e-6,
                    "{k}: point {i} is {d} from {a}..{z}"
                );
            }
        }
        for w in path.windows(2).skip(1).step_by(2) {
            assert_eq!(w[0], w[1], "{k}: the chain breaks");
        }
    }
    // Coarsest first; a pixel twice the coarsest tolerance picks it, a fine pixel none.
    assert!(b.lods.windows(2).all(|w| w[0].tolerance > w[1].tolerance));
    assert_eq!(b.pick_lod(b.lods[0].tolerance * 2.0), Some(0));
    assert_eq!(
        b.pick_lod(b.lods[0].tolerance * 1.9),
        (b.lods.len() > 1).then_some(1)
    );
    assert_eq!(b.pick_lod(1e-9), None);
    assert_eq!(b.pick_lod(f64::NAN), None);
    // A short toolpath is always drawn in full.
    assert!(buffers::build(&synthetic(1000)).unwrap().lods.is_empty());
}

/// `view.scene`'s instances (M5.20): each part's runs of triangles or curves, in order, with
/// their boxes; a solid's triangle or a drawing's curve finds its instance, and the picks name
/// it and outline its box. Counts that do not add up, a drawing without curve runs, a box that
/// does not read or too many instances are errors, never a panic.
#[test]
fn instances_decode_with_their_runs_and_bad_ones_are_errors() {
    let with = |v: &mut Value| {
        v["parts"][0]["instances"] = json!([
            { "id": "c-1", "bbox": { "min": [0, 0, 0], "max": [10, 10, 10] }, "triangles": 8 },
            { "id": "c-2", "bbox": { "min": [0, 0, 0], "max": [10, 10, 5] }, "triangles": 4 }
        ]);
        v["parts"][1]["instances"] = json!([
            { "id": "o-1", "bbox": { "min": [0, 0, 10], "max": [10, 0, 10] }, "curves": 1 },
            { "id": "o-2", "bbox": { "min": [10, 0, 10], "max": [10, 10, 10] }, "curves": 1 }
        ]);
    };
    let mut v = value();
    with(&mut v);
    let s = Scene::from_value(&v).unwrap();
    let ids: Vec<&str> = s.instances.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["c-1", "c-2", "o-1", "o-2"]);
    assert_eq!(s.instance_of("cube", 7).unwrap().id, "c-1");
    assert_eq!(s.instance_of("cube", 8).unwrap().id, "c-2");
    assert!(s.instance_of("cube", 12).is_none());
    assert_eq!(s.instance_of("outline", 1).unwrap().id, "o-2");
    let pick = pick::PickScene::new(s);
    let p = pick::Picked::Instance {
        part: "cube".into(),
        instance: "c-2".into(),
    };
    assert_eq!(p.describe(), "Instance c-2 of cube");
    assert_eq!(pick.outline(&p).len(), 12);
    assert_eq!(filter::PickKind::of(&p), filter::PickKind::Part);
    // A scene without instances has none.
    assert!(Scene::from_value(&value()).unwrap().instances.is_empty());

    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "hold 13 triangles",
            Box::new(|v| v["parts"][0]["instances"][0]["triangles"] = json!(9)),
        ),
        (
            "is not a count",
            Box::new(|v| v["parts"][0]["instances"][0]["triangles"] = json!(-1)),
        ),
        (
            "/curves is missing",
            Box::new(|v| {
                v["parts"][1]["instances"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("curves");
            }),
        ),
        (
            "need its curve_lines",
            Box::new(|v| {
                v["parts"][1].as_object_mut().unwrap().remove("curve_lines");
            }),
        ),
        (
            "bbox: min is above max",
            Box::new(|v| v["parts"][0]["instances"][1]["bbox"]["min"] = json!([0, 0, 50])),
        ),
        (
            "/id is not a string",
            Box::new(|v| v["parts"][0]["instances"][1]["id"] = json!(3)),
        ),
        (
            "is not a list",
            Box::new(|v| v["parts"][0]["instances"] = json!({})),
        ),
        (
            "more than 4096 instances",
            Box::new(|v| {
                let one = json!({ "id": "x", "bbox": { "min": [0, 0, 0], "max": [1, 1, 1] }, "triangles": 0 });
                v["parts"][0]["instances"] = json!(vec![one; 4097]);
            }),
        ),
    ];
    for (want, edit) in cases {
        let mut v = value();
        with(&mut v);
        edit(&mut v);
        let e = Scene::from_value(&v).unwrap_err();
        assert!(e.contains(want), "{want}: {e}");
    }
}

/// M2g.2: each part's share of the buffers is known, so a part hidden with the eye on its row
/// is left out of the draw calls: a solid's run of mesh vertices, a drawing's run of line
/// indices in every index list (the full one and each level of detail, which end with the same
/// drawing and stock pairs). Nothing is rebuilt; nothing hidden draws everything.
#[test]
fn a_hidden_part_is_left_out_of_the_draw_calls() {
    let s = Scene::from_value(&value()).unwrap();
    let b = buffers::build(&s).unwrap();
    assert_eq!(
        b.parts,
        [
            buffers::PartRanges {
                id: "cube".into(),
                mesh: 0..36,
                lines: 0..0
            },
            buffers::PartRanges {
                id: "outline".into(),
                mesh: 0..0,
                lines: 0..4
            },
        ]
    );
    assert_eq!(b.tail_indices, (2 + 12) * 2);
    let all = b.draw_ranges(0, &[], &[]);
    assert_eq!(all.mesh, vec![0..36]);
    assert_eq!(all.lines, vec![0..36]);
    // The cube hidden: no mesh; every line.
    let cube = b.draw_ranges(0, &["cube".to_owned()], &[]);
    assert!(cube.mesh.is_empty());
    assert_eq!(cube.lines, vec![0..36]);
    // The drawing hidden: the toolpath's 8 indices, then the stock's 24.
    let outline = b.draw_ranges(0, &["outline".to_owned()], &[]);
    assert_eq!(outline.mesh, vec![0..36]);
    assert_eq!(outline.lines, [0..8, 12..36]);
    // An unknown part, or an unknown list: nothing more hidden, no line drawn.
    assert_eq!(b.draw_ranges(0, &["other".to_owned()], &[]), all);
    assert!(b.draw_ranges(9, &[], &[]).lines.is_empty());
    // Dimmed (M2l.17): the part's runs apart, drawn dimmed; hidden wins over dimmed.
    let dim = b.draw_ranges(0, &[], &["outline".to_owned()]);
    assert_eq!(dim.mesh, vec![0..36]);
    assert_eq!(dim.lines, [0..8, 12..36]);
    assert!(dim.dim_mesh.is_empty());
    assert_eq!(dim.dim_lines, vec![8..12]);
    let dim = b.draw_ranges(0, &[], &["cube".to_owned()]);
    assert!(dim.mesh.is_empty());
    assert_eq!(dim.dim_mesh, vec![0..36]);
    assert!(dim.dim_lines.is_empty());
    let both = b.draw_ranges(0, &["cube".to_owned()], &["cube".to_owned()]);
    assert!(both.mesh.is_empty() && both.dim_mesh.is_empty());

    // In a level of detail the drawing's run is as far from the list's end.
    let mut big = synthetic(200_000);
    big.drawings = s.drawings.clone();
    let b = buffers::build(&big).unwrap();
    let l = b.lods.first().unwrap();
    let tail = b.tail_indices;
    let r = b.draw_ranges(1, &["outline".to_owned()], &[]);
    let start = l.count - tail;
    assert_eq!(r.lines, [0..start, start + 4..l.count]);
    // The indices left out are the drawing's: its four vertices, after the toolpath's.
    let at = |i: u32| {
        let k = i as usize * 4;
        u32::from_le_bytes(l.indices[k..k + 4].try_into().unwrap())
    };
    let first = big.toolpath.as_ref().unwrap().points.len() as u32;
    assert_eq!(
        (start..start + 4).map(at).collect::<Vec<_>>(),
        [first, first + 1, first + 2, first + 3]
    );
}

/// M2g.2: a hidden part is not picked, and hides nothing behind it.
#[test]
fn a_hidden_part_is_not_picked() {
    let mut p = pick::PickScene::new(Scene::from_value(&value()).unwrap());
    let mut c = Camera::default();
    c.set_view(StandardView::Top);
    c.fit(
        &Bounds {
            min: [0.0, 0.0, 0.0],
            max: [10.0, 10.0, 10.0],
        },
        1.0,
    );
    fn filter(hidden: &[String]) -> pick::PickFilter<'_> {
        pick::PickFilter {
            solids: true,
            kinds: super::filter::PickKinds::all(),
            hidden: &[],
            only_op: None,
            off_ops: &[],
            hidden_parts: hidden,
            playback: None,
        }
    }
    // On the cube's top, away from the toolpath and the drawing's lines.
    let [x, y, _] = c.project([2.0, 8.0, 10.0], 1.0);
    let tol = 0.01;
    assert_eq!(
        p.pick(&c, 1.0, [x, y], tol, filter(&[])),
        Some(pick::Picked::Part { id: "cube".into() })
    );
    let cube = ["cube".to_owned()];
    assert_eq!(p.pick(&c, 1.0, [x, y], tol, filter(&cube)), None);
    assert!(p.solid_at(&c, 1.0, [x, y], &cube).is_none());
    assert!(p.solid_at(&c, 1.0, [x, y], &[]).is_some());
}
