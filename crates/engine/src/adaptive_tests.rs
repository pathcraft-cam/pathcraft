//! The `adaptive` kind (M4.11) through the engine: `job.run` plans it on the in-process
//! material, links, posts and verifies it against the setup's `verify_part`; its diagnostics
//! (`engagement_limited`) come located; a setup the reference cannot derive names what it
//! needs; a cancel stops it inside its plan and keeps nothing.

use crate::tests::ctx_with;
use crate::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// A DXF in mm with the 40 × 30 mm square from (0, 0), sharp corners.
fn square_dxf() -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    t += "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n";
    for (x, y) in [(0, 0), (40, 0), (40, 30), (0, 30)] {
        t += &format!("10\n{x}\n20\n{y}\n");
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// A closed box from `lo` to `hi` with a rectangular pocket from `p0` to `p1` (in plan) sunk
/// from its top down to `floor`, as binary STL: the finished shape of the pocket job.
fn pocketed_box_stl(lo: Vec3, hi: Vec3, p0: (f64, f64), p1: (f64, f64), floor: f64) -> Vec<u8> {
    let corner = |i: usize| {
        Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    let mut vertices: Vec<Vec3> = (0..8).map(corner).collect();
    // The pocket's rim (8..12) and floor (12..16), counter-clockwise seen from +Z.
    let rect = [(p0.0, p0.1), (p1.0, p0.1), (p1.0, p1.1), (p0.0, p1.1)];
    vertices.extend(rect.iter().map(|&(x, y)| Vec3::new(x, y, hi.z)));
    vertices.extend(rect.iter().map(|&(x, y)| Vec3::new(x, y, floor)));
    let mut triangles = vec![
        // Bottom and the four outer sides (as `tests::box_stl`).
        [0, 2, 3],
        [0, 3, 1],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    // The top: the ring between the outer edge (4, 5, 7, 6) and the rim.
    let outer: [u32; 4] = [4, 5, 7, 6];
    for k in 0..4u32 {
        let (a, b) = (outer[k as usize], outer[((k + 1) % 4) as usize]);
        let (pa, pb) = (8 + k, 8 + (k + 1) % 4);
        triangles.push([a, b, pb]);
        triangles.push([a, pb, pa]);
    }
    // The pocket's walls, facing into it, and its floor.
    for k in 0..4u32 {
        let (pa, pb) = (8 + k, 8 + (k + 1) % 4);
        let (fa, fb) = (12 + k, 12 + (k + 1) % 4);
        triangles.push([pa, pb, fb]);
        triangles.push([pa, fb, fa]);
    }
    triangles.push([12, 13, 14]);
    triangles.push([12, 14, 15]);
    pathcraft_mesh::stl::write_binary(&Mesh::new(vertices, triangles).unwrap())
}

const DEPTH: f64 = 3.0;

/// The finished block: the square (placed at 30, 15 on the 100 × 60 × 21 stock) pocketed
/// `DEPTH` deep.
fn finished_stl() -> Vec<u8> {
    pocketed_box_stl(
        Vec3::ZERO,
        Vec3::new(100.0, 60.0, 21.0),
        (30.0, 15.0),
        (70.0, 45.0),
        21.0 - DEPTH,
    )
}

/// The block job with the square cleared adaptively `DEPTH` deep with the 6 mm end mill
/// (`adaptive`'s parameters), after the operations `before`; verified against the finished
/// shape when `verify` is set.
fn job(adaptive: Value, before: &[Value], verify: bool) -> Value {
    let (dxf, stl) = (square_dxf(), finished_stl());
    let (dh, sh) = (sha256::hex(&dxf), sha256::hex(&stl));
    commands::job::example_job_with(|v| {
        v["parts"] = json!([
            { "id": "plate", "source": { "path": "plate.dxf", "sha256": dh, "format": "dxf" },
              "transform": [[1,0,0,30],[0,1,0,15],[0,0,1,21]] },
            { "id": "finished", "source": { "path": "finished.stl", "sha256": sh, "format": "stl" } }
        ]);
        let mut ops: Vec<Value> = before.to_vec();
        ops.push(json!({ "id": "clear", "tool": "flat6", "kind": { "adaptive": adaptive },
            "geometry": { "part": "plate" },
            "heights": { "bottom": -DEPTH }, "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 } }));
        v["setups"][0]["operations"] = json!(ops);
        if verify {
            v["setups"][0]["verify_part"] = json!("finished");
        }
    })
}

fn files(job: &Value) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("j/plate.dxf", square_dxf()),
        ("j/finished.stl", finished_stl()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ]
}

fn call(ctx: &mut Ctx, id: &str, params: Value) -> Result<Value, CommandError> {
    Registry::new().invoke(ctx, id, params)
}

/// Every program must pass the verifier: the adaptive pocket, planned on the stock (no
/// earlier operation), verifies against the finished shape with no gouge; its moves run at
/// modulated feeds; what it leaves in the sharp corners is reported, located at the kind.
#[test]
fn an_adaptive_pocket_runs_and_verifies_against_its_finished_shape() {
    let j = job(json!({}), &[], true);
    let mut ctx = ctx_with(&files(&j));
    let v = call(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    assert_eq!(r["metrics"]["max_gouge_mm"], json!(0.0), "{r:#}");
    let diags = v["diagnostics"].as_array().unwrap();
    // The 6 mm tool cannot reach the square's sharp corners (`unreachable`), and the corner
    // radius of the pass along the walls leaves a sliver inside its reach (`engagement_limited`,
    // an info per corner).
    let limited: Vec<&Value> = diags
        .iter()
        .filter(|d| d["code"] == json!("engagement_limited"))
        .collect();
    assert!(!limited.is_empty(), "{diags:#?}");
    for d in &limited {
        assert_eq!(
            d["location"]["pointer"],
            json!("/setups/0/operations/0/kind/adaptive"),
            "{d}"
        );
    }
    assert!(
        diags.iter().any(|d| d["code"] == json!("unreachable")),
        "{diags:#?}"
    );
    assert!(
        diags.iter().any(|d| d["code"] == json!("verify_part")
            && d["message"].as_str().unwrap().contains("`finished`")),
        "{diags:#?}"
    );
    // Feed modulation (on by default): the cutting moves run at more than one feed, none above
    // three times the cut feed.
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    let mut feeds: Vec<f64> = text
        .split_whitespace()
        .filter_map(|w| w.strip_prefix('F'))
        .filter_map(|f| f.parse().ok())
        .collect();
    feeds.sort_by(f64::total_cmp);
    feeds.dedup();
    assert!(feeds.len() > 3, "{feeds:?}");
    assert!(feeds.iter().all(|&f| f <= 3.0 * 1200.0 + 1e-9), "{feeds:?}");
    // The plan enters with vertical plunges of its own (no ramp or helix): every move down
    // into the pocket is a straight Z move.
    let off = job(json!({ "feed_modulation": false }), &[], true);
    let mut ctx = ctx_with(&files(&off));
    let v = call(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    let cut_feeds: Vec<&str> = text
        .split_whitespace()
        .filter(|w| w.starts_with('F'))
        .collect();
    assert!(
        cut_feeds.iter().all(|f| *f == "F1200" || *f == "F300"),
        "{cut_feeds:?}"
    );
}

/// The reference derives no part for adaptive clearing yet (an oracle path): without
/// `verify_part` the run is `unsupported` at it and names the remedy, never verified against a
/// part that leaves the pocket out.
#[test]
fn without_verify_part_the_run_names_the_finished_shape_it_needs() {
    let j = job(json!({}), &[], false);
    let mut ctx = ctx_with(&files(&j));
    let e = call(&mut ctx, "job.run", json!({ "path": "j/job.json" })).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert!(
        e.message.contains("operation `clear` is adaptive clearing")
            && e.message.contains("`verify_part`"),
        "{e}"
    );
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/verify_part".into()),
            line: None,
            column: None,
        })
    );
    // Planning alone needs no finished shape.
    let v = call(
        &mut ctx,
        "toolpath.generate",
        json!({ "path": "j/job.json" }),
    )
    .unwrap();
    assert!(v["value"]["operations"][0]["chains"].as_u64().unwrap() > 0);
}

/// Adaptive clearing plans on what the earlier operations left: after a pocket of the same
/// square down to half the depth it clears only the lower level, and after a pocket to the full
/// depth nothing is left for it (`nothing_to_cut`, never an empty program); a change of the
/// earlier pocket plans it again (its plan key holds the earlier ones').
#[test]
fn adaptive_clears_only_what_the_earlier_operations_left() {
    let feeds = json!({ "rpm": 18000, "cut": 1200, "plunge": 300 });
    let rough = |bottom: f64| {
        json!({ "id": "rough", "tool": "flat6", "geometry": { "part": "plate" },
            "kind": { "pocket": {} }, "heights": { "bottom": bottom }, "feeds": feeds })
    };
    let length = |v: &Value, op: usize| {
        v["value"]["operations"][op]["feed_length"]
            .as_f64()
            .unwrap()
    };
    let generate = |j: &Value| {
        let mut ctx = ctx_with(&files(j));
        call(
            &mut ctx,
            "toolpath.generate",
            json!({ "path": "j/job.json" }),
        )
    };
    let alone = generate(&job(json!({}), &[], true)).unwrap();
    // The default step down of the 6 mm tool (1.5 mm) gives two levels.
    let half = generate(&job(json!({}), &[rough(-DEPTH / 2.0)], true)).unwrap();
    let (on_stock, on_rest) = (length(&alone, 0), length(&half, 1));
    assert!(
        on_rest > 0.3 * on_stock && on_rest < 0.7 * on_stock,
        "after the pocket {on_rest} mm, on the stock {on_stock} mm"
    );
    let e = generate(&job(json!({}), &[rough(-DEPTH)], true)).unwrap_err();
    assert_eq!(e.code, "nothing_to_cut", "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/operations/1/geometry".into()),
            line: None,
            column: None,
        })
    );

    // One session: a changed earlier pocket gives the adaptive operation a new plan.
    let j = job(json!({}), &[rough(-DEPTH / 2.0)], true);
    let mut ctx = ctx_with(&files(&j));
    call(&mut ctx, "job.open", json!({ "path": "j/job.json" })).unwrap();
    let first = call(&mut ctx, "toolpath.generate", json!({ "session": true })).unwrap();
    assert_eq!(
        first["value"]["operations"][1],
        half["value"]["operations"][1]
    );
    call(
        &mut ctx,
        "op.update",
        json!({ "id": "rough", "changes": { "heights": { "bottom": -1.0 } } }),
    )
    .unwrap();
    let second = call(&mut ctx, "toolpath.generate", json!({ "session": true })).unwrap();
    assert!(length(&second, 1) > on_rest, "{second:#}");
}

/// A cancel inside adaptive's plan stops `toolpath.generate` with `cancelled` there, and the
/// plan cache keeps nothing: the retry equals a fresh run.
#[test]
fn a_cancel_stops_adaptive_inside_its_plan() {
    let j = job(json!({}), &[], true);
    let mut ctx = ctx_with(&files(&j));
    let params = json!({ "path": "j/job.json" });
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = Arc::clone(&seen);
    ctx.cancel = Cancel::with_probe(Arc::new(move |at| {
        if let Ok(mut v) = s.lock() {
            v.push(at.file().replace('\\', "/"));
        }
    }));
    let fresh = call(&mut ctx, "toolpath.generate", params.clone()).unwrap();
    let seen = seen.lock().unwrap().clone();
    let inside: Vec<usize> = (0..seen.len())
        .filter(|&i| seen[i].contains("strategy/src/adaptive/"))
        .collect();
    assert!(inside.len() > 2, "{seen:?}");
    let k = inside[inside.len() / 2];

    let mut c = ctx_with(&files(&j));
    c.cancel = Cancel::after(k as u64);
    let e = call(&mut c, "toolpath.generate", params.clone()).unwrap_err();
    assert_eq!(e.code, code::CANCELLED, "{e}");
    assert_eq!(c.cancel.checks(), k as u64 + 1);
    c.cancel = Cancel::never();
    let retry = call(&mut c, "toolpath.generate", params).unwrap();
    assert_eq!(retry["value"], fresh["value"]);
}
