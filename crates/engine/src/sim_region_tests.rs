//! The thread region's stock in simulation (M5.49, D92): `sim.stock` draws the tri-dexel
//! columns the oracle judged a thread mill on as a mesh, and the drawn mesh is the oracle's
//! stock: a vertical line through each column meets it exactly at the ends of the column's
//! intervals, and the mesh's cells are the region's.

use crate::tests::ctx_with;
use crate::*;
use serde_json::json;

/// The mesh of a `region` value: positions and triangles.
fn decode(region: &Value) -> (Vec<[f32; 3]>, Vec<[u32; 3]>, Vec<[i32; 3]>) {
    let bytes = |k: &str| base64::decode(region[k].as_str().unwrap()).unwrap();
    let f: Vec<f32> = bytes("positions_f32")
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let i: Vec<u32> = bytes("indices_u32")
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let s: Vec<i32> = bytes("spans_i32")
        .chunks_exact(4)
        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    (
        f.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
        i.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
        s.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
    )
}

/// The heights at which the vertical line through `(x, y)` crosses the mesh, rising.
fn crossings(p: &[[f32; 3]], t: &[[u32; 3]], x: f64, y: f64) -> Vec<f64> {
    let mut zs = Vec::new();
    for tri in t {
        let [a, b, c] = tri.map(|k| p[k as usize].map(f64::from));
        let d = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if d.abs() < 1e-12 {
            continue; // a side face
        }
        let u = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / d;
        let v = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / d;
        if u > 0.0 && v > 0.0 && u + v < 1.0 {
            zs.push(a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]));
        }
    }
    zs.sort_by(f64::total_cmp);
    zs
}

/// M5.49's comparison: on the M6 × 1 tapped block, `sim.stock` after the last step draws the
/// thread region, and its mesh is the oracle's region stock (`region_snapshots` on the
/// simulation's own files and input), column for column: the line through a point of each
/// column crosses the mesh at its intervals' ends (to f32), nowhere else; the spans cover
/// exactly the region's columns. Before any thread-mill move there is no region.
#[test]
fn the_drawn_thread_region_is_the_oracles_stock() {
    let mut ctx = ctx_with(&crate::thread_tests::m6_block_files());
    let r = Registry::new();
    let v = r
        .invoke(
            &mut ctx,
            "sim.stock",
            json!({ "path": "j/job.json", "include_path": false, "at_many": [0] }),
        )
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let value = &v["value"];
    let region = &value["stock"]["region"];
    assert!(
        region.is_object(),
        "no region: {:#}",
        value["stock"]["cell_mm"]
    );
    assert!(region.get("unsupported").is_none(), "{region:#}");
    // Step 0: nothing cut, no region.
    assert!(value["stocks"][0]["stock"].get("region").is_none());

    let (p, t, spans) = decode(region);
    assert_eq!(region["triangles"], json!(t.len()));
    assert!(!t.is_empty());
    let sim = ctx.session.simulations.values().next().unwrap();
    let steps = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS)
        .unwrap()
        .steps;
    let oracle = pathcraft_oracle::region_snapshots(
        &sim.files,
        &sim.input,
        &[sim::snapshot_at(&steps, steps.len())],
        &Cancel::never(),
    )
    .unwrap()
    .remove(0)
    .expect("the oracle's region");
    let c = oracle.cell();
    assert_eq!(region["cell_mm"], json!(c));
    assert_eq!(region["columns"], json!(oracle.columns().count()));
    // Some column holds the thread: more than one interval (the teeth's grooves).
    assert!(oracle.columns().any(|(_, iv)| iv.len() > 1));
    let mut cells: Vec<(i64, i64)> = Vec::new();
    for s in &spans {
        for i in s[1]..s[2] {
            cells.push((i64::from(i), i64::from(s[0])));
        }
    }
    cells.sort_unstable();
    let mut want: Vec<(i64, i64)> = oracle.columns().map(|(k, _)| k).collect();
    want.sort_unstable();
    assert_eq!(cells, want);
    for ((i, j), iv) in oracle.columns() {
        // A point inside the cell, off its quads' diagonals.
        let (x, y) = ((i as f64 + 0.3) * c, (j as f64 + 0.6) * c);
        let zs = crossings(&p, &t, x, y);
        let ends: Vec<f64> = iv.iter().flat_map(|&(lo, hi)| [lo, hi]).collect();
        assert_eq!(zs.len(), ends.len(), "column ({i}, {j}): {zs:?} vs {iv:?}");
        for (a, b) in zs.iter().zip(&ends) {
            assert!(
                (a - b).abs() <= 1e-5 * b.abs().max(1.0),
                "column ({i}, {j}): {zs:?} vs {iv:?}"
            );
        }
    }
}
