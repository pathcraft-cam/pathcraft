//! STEP parts in `part.import` and `job.run` (architecture §3, "STEP import"): read and verified
//! with the `step` feature, an error that suggests STL or 3MF without it (the browser build).

use crate::Registry;
use crate::code;
use crate::tests::ctx_with;
use serde_json::json;

#[cfg(feature = "step")]
use crate::tests::block_files;
#[cfg(feature = "step")]
use pathcraft_import::step::box_file;

/// The block job of `tests::block_files` with its part as a STEP file of the same box.
#[cfg(feature = "step")]
fn step_block_files() -> Vec<(&'static str, Vec<u8>)> {
    let step = box_file([100.0, 60.0, 20.0], false).into_bytes();
    let hash = crate::sha256::hex(&step);
    let (_, job) = block_files();
    let mut job = job;
    job["parts"][0]["source"] = json!({ "path": "part.step", "sha256": hash, "format": "step" });
    vec![
        ("corpus/block/part.step", step),
        (
            "corpus/block/job.json",
            serde_json::to_vec_pretty(&job).unwrap(),
        ),
    ]
}

#[cfg(feature = "step")]
#[test]
fn part_import_reads_a_step_file() {
    let r = Registry::new();
    let mut ctx = ctx_with(&[
        ("p.step", box_file([10.0, 20.0, 30.0], false).into_bytes()),
        ("p.stp", box_file([1.0, 2.0, 3.0], true).into_bytes()),
    ]);
    let v = r
        .invoke(&mut ctx, "part.import", json!({ "path": "p.step" }))
        .unwrap();
    assert_eq!(v["value"]["triangles"], json!(12));
    assert_eq!(v["value"]["bbox"]["max"], json!([10.0, 20.0, 30.0]));
    assert_eq!(v["diagnostics"][0]["code"], json!("bounding_box"));
    let summary = v["diagnostics"][0]["message"].as_str().unwrap();
    assert!(summary.contains("STEP (units in file: mm)"), "{summary}");
    // The file is in inches: the part must say so, and then it is scaled.
    let e = r
        .invoke(&mut ctx, "part.import", json!({ "path": "p.stp" }))
        .unwrap_err();
    assert_eq!(e.code, code::IMPORT_FAILED);
    assert!(e.message.contains("set units_in_file to inch"), "{e}");
    assert!(e.message.contains("STL or 3MF"), "{e}");
    let v = r
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "p.stp", "units_in_file": "inch" }),
        )
        .unwrap();
    assert_eq!(
        v["value"]["bbox"]["max"],
        json!([25.4, 50.8, 76.19999999999999])
    );
}

/// A STEP file that fails validation is an import error, never a part.
#[cfg(feature = "step")]
#[test]
fn part_import_refuses_a_broken_step_file() {
    let broken = box_file([10.0, 20.0, 30.0], false)
        .replace("CLOSED_SHELL('',(#", "CLOSED_SHELL('',(#999999,#");
    let mut ctx = ctx_with(&[("bad.step", broken.into_bytes())]);
    let e = Registry::new()
        .invoke(&mut ctx, "part.import", json!({ "path": "bad.step" }))
        .unwrap_err();
    assert_eq!(e.code, code::IMPORT_FAILED);
    assert!(e.message.contains("STL or 3MF"), "{e}");
    assert!(!ctx.session.parts.contains_key("bad.step"));
}

/// The block job faced from a STEP part: the same verified result as from the STL, and the
/// oracle's report states the tessellation tolerance.
#[cfg(feature = "step")]
#[test]
fn job_run_faces_a_step_part() {
    let files = step_block_files();
    let mut ctx = ctx_with(&files);
    let v = match Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "corpus/block/job.json" }),
    ) {
        Ok(v) => v,
        Err(e) => panic!(
            "{e}\n{}",
            serde_json::to_string_pretty(&e.diagnostics).unwrap()
        ),
    };
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true));
    assert_eq!(report["metrics"]["tessellation_tol_mm"], json!(0.01));
    let (stl_files, _) = block_files();
    let mut stl_ctx = ctx_with(&stl_files);
    let stl = Registry::new()
        .invoke(
            &mut stl_ctx,
            "job.run",
            json!({ "path": "corpus/block/job.json" }),
        )
        .unwrap();
    // The same box from STEP and from STL: the same program.
    assert_eq!(v["value"]["files"], stl["value"]["files"]);
}

/// Without the `step` feature (the browser build), a STEP part is an `unsupported` error that
/// says so and suggests STL or 3MF.
#[cfg(not(feature = "step"))]
#[test]
fn builds_without_step_say_so() {
    let mut ctx = ctx_with(&[("p.step", b"ISO-10303-21;".to_vec())]);
    let e = Registry::new()
        .invoke(&mut ctx, "part.import", json!({ "path": "p.step" }))
        .unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("does not read STEP"), "{e}");
    assert!(e.message.contains("STL or 3MF"), "{e}");
}
