//! A setup's declared regions (`verify_ignore`, D141) reach the oracle: leftover inside one is
//! excused and reported as `ignored_leftover`, and a gouge inside one still blocks.

use crate::faces_tests::mushroom;
use crate::faces_tests::mushroom_job;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sha256;
use crate::tests::ctx_with;
use serde_json::Value;
use serde_json::json;

/// The mushroom cut out with its tabs from stock 10 mm larger than its head on every side, so
/// that a frame of full-height stock stays round the profile's slot. In the workpiece frame
/// (origin at the stock's min corner, top) the stock spans 0..53 and the head 11.5..41.5; the
/// tool's slot reaches 6 mm beyond the head.
fn framed(stl: &[u8]) -> Value {
    let mut job = mushroom_job(stl, 2.0);
    job["setups"][0]["stock"]["shape"] =
        json!({ "box": { "min": [-10, -10, 0], "max": [43, 43, 10] } });
    job
}

/// The frame as four strips from the stock's edge to 2.5 mm short of the head: each reaches
/// into the slot, so the rounded corners of the slot's outside leave nothing undeclared.
fn frame_strips() -> Value {
    let strip = |x0: f64, y0: f64, x1: f64, y1: f64| json!({ "polygon": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] });
    json!([
        strip(0.0, 0.0, 9.0, 53.0),
        strip(44.0, 0.0, 53.0, 53.0),
        strip(0.0, 0.0, 53.0, 9.0),
        strip(0.0, 44.0, 53.0, 53.0),
    ])
}

fn judge(files: &[(&str, Vec<u8>)], job: Value) -> pathcraft_oracle::Report {
    let ctx = ctx_with(files);
    let loaded = load_job(
        &ctx,
        &JobSource {
            path: None,
            job: Some(job),
            session: false,
        },
    )
    .unwrap();
    pipeline::check_setup(&ctx, &loaded, None)
        .unwrap()
        .judged
        .report()
        .clone()
}

#[test]
fn leftover_inside_a_declared_region_is_excused_and_reported() {
    let stl = pathcraft_mesh::stl::write_binary(&mushroom());
    let files = [("dome.stl", stl.clone())];
    // Undeclared, the frame the profile cuts free is scrap (D162), not leftover.
    let bare = judge(&files, framed(&stl));
    assert!(bare.count("scrap") > 0, "{:#?}", bare.findings);
    assert_eq!(bare.count("unexpected_leftover"), 0, "{:#?}", bare.findings);
    // Declared, it is the job's: excused and reported as ignored leftover, not scrap.
    let mut job = framed(&stl);
    job["setups"][0]["verify_ignore"] = frame_strips();
    let declared = judge(&files, job);
    crate::zlevel_tests::assert_passes(&declared);
    assert_eq!(
        declared.count("unexpected_leftover"),
        0,
        "{:#?}",
        declared.findings
    );
    // The two tabs and the frame: far more area than the two 10 x 6 mm tabs.
    let excused: f64 = declared
        .findings
        .iter()
        .filter(|f| f.code == "ignored_leftover")
        .filter_map(|f| {
            f.detail
                .as_deref()?
                .strip_prefix("area_mm2=")?
                .parse::<f64>()
                .ok()
        })
        .sum();
    assert!(excused > 500.0, "{:#?}", declared.findings);
}

/// A box over the whole stock, 0..10 high in the job frame: every cut of the profile goes into
/// it.
fn slab() -> pathcraft_mesh::Mesh {
    use pathcraft_geom::Vec3;
    let (lo, hi) = (-10.0, 43.0);
    let v: Vec<Vec3> = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { lo } else { hi },
                if i & 2 == 0 { lo } else { hi },
                if i & 4 == 0 { 0.0 } else { 10.0 },
            )
        })
        .collect();
    // Outward-facing, counter-clockwise seen from outside.
    let t = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    pathcraft_mesh::Mesh::new(v, t).unwrap()
}

#[test]
fn a_gouge_inside_a_declared_region_still_blocks() {
    let stl = pathcraft_mesh::stl::write_binary(&mushroom());
    let finished = pathcraft_mesh::stl::write_binary(&slab());
    let mut job = framed(&stl);
    job["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "slab", "source": {
            "path": "slab.stl", "sha256": sha256::hex(&finished), "format": "stl" } }));
    job["setups"][0]["operations"][0]["geometry"]["part"] = job["parts"][0]["id"].clone();
    job["setups"][0]["verify_part"] = json!("slab");
    // One region over the whole stock, any height.
    job["setups"][0]["verify_ignore"] =
        json!([{ "polygon": [[-1, -1], [54, -1], [54, 54], [-1, 54]] }]);
    let report = judge(&[("dome.stl", stl), ("slab.stl", finished)], job);
    assert!(!report.pass);
    assert!(report.count("gouge") > 0, "{:#?}", report.findings);
    assert!(report.metrics.max_gouge_mm > 0.0);
}
