//! A chamfer on picked edges of a STEP part (D137, M2j.16; `strategy::chamfer::edges`): the
//! picked edges chain into closed loops, each bevelled as a drawing's edge at the stock top, so a
//! box's top edges are cut move for move as the rectangle of its outline drawn at that height;
//! a hole's top edge is an inside chamfer. What the reference's scope (M2j.15) leaves out is
//! `unsupported` with its reasons: an open chain naming its ends, an edge with no wall below or
//! no flat top above, a bevel deeper than its wall, bevels that meet, an edge below the stock
//! top. A side the faces contradict is a warning (D132).
#![cfg(feature = "step")]

use crate::CommandError;
use crate::Registry;
use crate::sha256;
use crate::tests::ctx_with;
use pathcraft_import::step::Limits;
use pathcraft_import::step::block_file;
use pathcraft_import::step::box_file;
use pathcraft_mesh::stl::Units;
use serde_json::Value;
use serde_json::json;

/// The edges of `step` whose faces include one lying as `top` says (its normal +Z) and whose
/// points all lie at height `z`, in the import's order.
fn edges_at(step: &str, z: f64) -> Vec<u32> {
    let (m, report) =
        pathcraft_import::step::read(step.as_bytes(), Units::Millimetres, Limits::default())
            .unwrap();
    report
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.vertices
                .iter()
                .all(|&v| (m.vertices()[v as usize].z - z).abs() < 1e-9)
        })
        .map(|(i, _)| i as u32)
        .collect()
}

/// A job chamfering `width` mm on the STEP part `part.step` with `geometry`, in a stock box
/// `min`..`max` whose top is the part's; a 90° chamfer mill 30 mm across.
fn job(step: &[u8], geometry: Value, side: &str, width: f64, max: [f64; 3]) -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "edge chamfer" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "cham", "tool": {
                "number": 1, "name": "90° chamfer mill, 30 mm",
                "cutter": { "kind": "chamfer", "d": 30, "angle": 90, "tip_d": 1 },
                "flute_length": 20, "shank_d": 12, "stickout": 40, "gauge_length": 80,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": { "path": "part.step", "sha256": sha256::hex(step), "format": "step" }
        }],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [-10, -10, 0], "max": max } },
                "material": "aluminium"
            },
            "wcs": {
                "register": "G54",
                "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } }
            },
            "operations": [{
                "id": "chamfer", "tool": "cham", "geometry": geometry,
                "kind": { "chamfer": { "width": width, "side": side } },
                "feeds": { "rpm": 18000, "cut": 800, "plunge": 300 },
                "heights": {}
            }]
        }]
    })
}

fn picked(step: &[u8], edges: &[u32]) -> Value {
    json!({ "part": "block", "select": { "edges": edges }, "faces_sha256": sha256::hex(step) })
}

/// The program `toolpath.generate` plans for `job` (the part's file beside it), or its error.
fn generate(files: &[(&'static str, Vec<u8>)], job: &Value) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(&mut ctx, "toolpath.generate", json!({ "job": job }))
}

/// The IR program of `job`, as text, with every number rounded to 1e-6 mm.
fn program(files: &[(&'static str, Vec<u8>)]) -> String {
    let ctx = ctx_with(files);
    let source = crate::load::JobSource {
        path: Some("j/job.json".into()),
        job: None,
        session: false,
    };
    let loaded = crate::load::load_job(&ctx, &source).unwrap();
    let g = crate::pipeline::generate(&ctx, &loaded, None).unwrap_or_else(|e| panic!("{e}"));
    format!("{:?}", g.program)
}

/// A box's four top edges are one loop around its top face: the chamfer bevels its outline as
/// it bevels the same rectangle drawn at the stock top, the same program to the last bit.
#[test]
fn a_boxs_top_edges_are_cut_as_its_drawn_outline() {
    let step = box_file([30.0, 20.0, 10.0], false).into_bytes();
    let top = edges_at(std::str::from_utf8(&step).unwrap(), 10.0);
    assert_eq!(top.len(), 4, "{top:?}");
    let on_edges = job(
        &step,
        picked(&step, &top),
        "outside",
        1.0,
        [40.0, 30.0, 10.0],
    );
    let dxf = crate::corpus_tests::dxf(
        4,
        &[vec![
            (0.0, 0.0, 0.0),
            (30.0, 0.0, 0.0),
            (30.0, 20.0, 0.0),
            (0.0, 20.0, 0.0),
        ]],
        &[],
    )
    .into_bytes();
    let mut on_drawing = on_edges.clone();
    on_drawing["parts"] = json!([{
        "id": "block",
        "source": { "path": "part.dxf", "sha256": sha256::hex(&dxf), "format": "dxf" },
        "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 10]]
    }]);
    on_drawing["setups"][0]["operations"][0]["geometry"] = json!({ "part": "block" });
    let a = program(&[
        ("j/part.step", step.clone()),
        ("j/job.json", serde_json::to_vec(&on_edges).unwrap()),
    ]);
    let b = program(&[
        ("j/part.dxf", dxf),
        ("j/job.json", serde_json::to_vec(&on_drawing).unwrap()),
    ]);
    assert!(a.contains("Move"), "{a}");
    assert_eq!(a, b);
}

/// A hole's top edge is an inside chamfer: it plans with `side: inside`. With `outside` the
/// tool would cut into the part, so that is `invalid_value` at the side naming both, and so are
/// the outline and the hole in one operation (D132, as for picked slopes).
#[test]
fn a_holes_top_edge_is_an_inside_chamfer() {
    let text = block_file([60.0, 40.0, 12.0], 6.0, &[[20.0, 20.0, 5.0]]);
    let step = text.clone().into_bytes();
    // The top edges at z = 12: the hole's a closed circle about (20, 20), the others the outline.
    let (m, report) =
        pathcraft_import::step::read(text.as_bytes(), Units::Millimetres, Limits::default())
            .unwrap();
    let on_hole = |v: &u32| {
        let p = m.vertices()[*v as usize];
        (pathcraft_geom::Vec2::new(p.x - 20.0, p.y - 20.0).length() - 5.0).abs() < 1e-6
    };
    let top = edges_at(&text, 12.0);
    let hole: Vec<u32> = top
        .iter()
        .copied()
        .filter(|&i| report.edges[i as usize].vertices.iter().all(on_hole))
        .collect();
    let outline: Vec<u32> = top.iter().copied().filter(|i| !hole.contains(i)).collect();
    assert!(!hole.is_empty() && !outline.is_empty());
    let files = |j: &Value| {
        vec![
            ("part.step", step.clone()),
            ("job", serde_json::to_vec(j).unwrap()),
        ]
    };
    let chamfer = |edges: &[u32], side: &str| {
        let j = job(&step, picked(&step, edges), side, 1.0, [70.0, 50.0, 12.0]);
        generate(&files(&j), &j)
    };
    let v = chamfer(&hole, "inside").unwrap_or_else(|e| panic!("{e}"));
    assert!(
        v["diagnostics"]
            .as_array()
            .is_none_or(|d| d.iter().all(|x| x["code"] != json!("faces_differ"))),
        "{v}"
    );
    let side_error = |e: CommandError, says: &[&str]| {
        assert_eq!(e.code, "invalid_value", "{e}");
        assert!(
            format!("{:?}", e.location).contains("/kind/chamfer/side"),
            "{e}"
        );
        for s in says {
            assert!(e.message.contains(s), "{s}: {e}");
        }
    };
    side_error(
        chamfer(&hole, "outside").unwrap_err(),
        &[
            "a cavity",
            "lies inside",
            "`outside` would put the tool into the part",
        ],
    );
    let both: Vec<u32> = outline.iter().chain(&hole).copied().collect();
    side_error(
        chamfer(&both, "outside").unwrap_err(),
        &["both the part's material", "and a cavity"],
    );
}

/// What the reference's scope leaves out is `unsupported` at the selection, with its reason.
#[test]
fn what_the_scope_leaves_out_is_unsupported() {
    let text = box_file([30.0, 20.0, 10.0], false);
    let step = text.clone().into_bytes();
    let top = edges_at(&text, 10.0);
    let bottom = edges_at(&text, 0.0);
    let files = vec![("part.step", step.clone())];
    let refused = |geometry: Value, width: f64, max: [f64; 3], why: &str| {
        let j = job(&step, geometry, "outside", width, max);
        let e = generate(&files, &j).unwrap_err();
        assert_eq!(e.code, "unsupported", "{why}: {e}");
        let at = format!("{:?}", e.location);
        assert!(at.contains("/geometry/select"), "{why}: {at}");
        assert!(e.message.contains(why), "{why}: {e}");
    };
    // Three of the four top edges: an open chain, naming its ends.
    refused(
        picked(&step, &top[..3]),
        1.0,
        [40.0, 30.0, 10.0],
        "do not close into a loop: the chain ends at",
    );
    // The bottom edges: the face below them faces down.
    refused(
        picked(&step, &bottom),
        1.0,
        [40.0, 30.0, 10.0],
        "neither a horizontal face above nor a vertical wall below",
    );
    // A box under a taller stock: its top is not the stock top.
    refused(
        picked(&step, &top),
        1.0,
        [40.0, 30.0, 15.0],
        "not at the stock top",
    );
    // A bevel 11 mm wide on a box 20 mm across (and 30 high): the bevels meet.
    let tall = box_file([30.0, 20.0, 30.0], false);
    let tall_step = tall.clone().into_bytes();
    let j = job(
        &tall_step,
        picked(&tall_step, &edges_at(&tall, 30.0)),
        "outside",
        11.0,
        [40.0, 30.0, 30.0],
    );
    let e = generate(&[("part.step", tall_step.clone())], &j).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("the bevels meet"), "{e}");
}

/// A bevel deeper than the wall below it is `unsupported`: a 2 mm plate's top edges bevelled
/// 3 mm deep.
#[test]
fn a_bevel_deeper_than_its_wall_is_unsupported() {
    let text = box_file([30.0, 20.0, 2.0], false);
    let step = text.clone().into_bytes();
    let top = edges_at(&text, 2.0);
    let mut j = job(
        &step,
        picked(&step, &top),
        "outside",
        3.0,
        [40.0, 30.0, 2.0],
    );
    j["setups"][0]["stock"]["shape"]["box"]["min"] = json!([-10, -10, -10]);
    let e = generate(&[("part.step", step.clone())], &j).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("deeper than the wall"), "{e}");
}
