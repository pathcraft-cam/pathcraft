//! STEP parts in `part.import` and `job.run` (architecture §3, "STEP import"): read and verified
//! with the `step` feature (on by default), an error that suggests STL or 3MF without it.

use crate::Location;
use crate::Registry;
use crate::code;
use crate::commands::part::part_format;
use crate::explain::PARSE_IN_PARAMS;
use crate::explain::explain;
use crate::explain::explain_at;
use crate::tests::block_files;
use crate::tests::ctx_with;
use pathcraft_job::PartFormat;
use serde_json::json;

#[cfg(feature = "step")]
use pathcraft_import::step::box_file;

/// The block job of `tests::block_files` with its part as a STEP file of the same box, named
/// `name` (in the job's folder).
#[cfg(feature = "step")]
fn step_block_files(name: &str) -> Vec<(String, Vec<u8>)> {
    let step = box_file([100.0, 60.0, 20.0], false).into_bytes();
    let hash = crate::sha256::hex(&step);
    let (_, job) = block_files();
    let mut job = job;
    job["parts"][0]["source"] = json!({ "path": name, "sha256": hash, "format": "step" });
    vec![
        (format!("corpus/block/{name}"), step),
        (
            "corpus/block/job.json".to_owned(),
            serde_json::to_vec_pretty(&job).unwrap(),
        ),
    ]
}

/// [`step_block_files`] run with `job.run`.
#[cfg(feature = "step")]
fn run_step_block(name: &str) -> serde_json::Value {
    let files = step_block_files(name);
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    match Registry::new().invoke(
        &mut ctx_with(&files),
        "job.run",
        json!({ "path": "corpus/block/job.json" }),
    ) {
        Ok(v) => v,
        Err(e) => panic!(
            "{name}: {e}\n{}",
            serde_json::to_string_pretty(&e.diagnostics).unwrap()
        ),
    }
}

/// The one mapping from an extension to a part format: `.stp` is STEP like `.step`, and the
/// case of the extension does not matter (CAD programs write `PART.STP`).
#[test]
fn part_format_names_step_for_stp_in_any_case() {
    for (path, want) in [
        ("p.step", Some(PartFormat::Step)),
        ("p.stp", Some(PartFormat::Step)),
        ("/w/PART.STP", Some(PartFormat::Step)),
        ("C:\\cad\\Part.Stp", Some(PartFormat::Step)),
        ("p.STEP", Some(PartFormat::Step)),
        ("p.STL", Some(PartFormat::Stl)),
        ("p.3MF", Some(PartFormat::ThreeMf)),
        ("p.Dxf", Some(PartFormat::Dxf)),
        ("p.SVG", Some(PartFormat::Svg)),
        ("p.obj", None),
        ("p", None),
        ("dir.stl/part", None),
        ("p.", None),
    ] {
        assert_eq!(part_format(path), want, "{path}");
    }
}

/// `part.import` reports the format a part entry names, `step` for a `.stp` file, so a front end
/// copies it into the job instead of the extension (the desktop app wrote `"format": "stp"`,
/// which the job format refused).
#[test]
fn part_import_reports_the_format() {
    let (files, _) = block_files();
    let mut ctx = ctx_with(&files);
    let v = Registry::new()
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "corpus/block/part.stl" }),
        )
        .unwrap();
    assert_eq!(v["value"]["format"], json!("stl"));
    #[cfg(feature = "step")]
    {
        let bytes = box_file([10.0, 20.0, 30.0], false).into_bytes();
        let mut ctx = ctx_with(&[("p.stp", bytes.clone()), ("/w/PART.STP", bytes)]);
        for path in ["p.stp", "/w/PART.STP"] {
            let v = Registry::new()
                .invoke(&mut ctx, "part.import", json!({ "path": path }))
                .unwrap();
            assert_eq!(v["value"]["format"], json!("step"), "{path}");
            assert_eq!(v["value"]["triangles"], json!(12), "{path}");
        }
    }
}

/// A part entry with the extension as its format (`stp`) is refused by `job.edit` as a `parse`
/// error at the patch, and that is explained as a malformed request, not as a file to correct.
#[test]
fn an_unreadable_patch_is_explained_as_a_request() {
    let (files, _) = block_files();
    let mut ctx = ctx_with(&files);
    let r = Registry::new();
    r.invoke(
        &mut ctx,
        "job.open",
        json!({ "path": "corpus/block/job.json" }),
    )
    .unwrap();
    let part = json!({
        "id": "p2",
        "source": { "path": "p.stp", "sha256": "0".repeat(64), "format": "stp" },
    });
    let e = r
        .invoke(
            &mut ctx,
            "job.edit",
            json!({ "patch": [{ "op": "add", "path": "/parts/-", "value": part }] }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_JOB);
    let d = &e.diagnostics[0];
    assert_eq!(d.code, "parse");
    assert!(d.message.contains("unknown variant `stp`"), "{}", d.message);
    let at = Location::Param {
        pointer: "/patch".into(),
    };
    assert_eq!(d.location.as_ref(), Some(&at));
    let x = explain_at(&d.code, d.location.as_ref()).unwrap();
    assert_eq!(x, &PARSE_IN_PARAMS);
    assert!(x.meaning.contains("fault in PathCraft"), "{}", x.meaning);
    assert!(!x.meaning.contains("line and column"), "{}", x.meaning);
    // In a file it stays a file to correct.
    let file = Location::File {
        path: "job.json".into(),
        pointer: None,
        line: Some(3),
        column: Some(7),
    };
    assert_eq!(explain_at("parse", Some(&file)), explain("parse"));
    assert_eq!(explain_at("parse", None), explain("parse"));
    assert_ne!(explain("parse"), Some(&PARSE_IN_PARAMS));
    // Other codes at params keep their one explanation.
    assert_eq!(
        explain_at("invalid_params", Some(&at)),
        explain("invalid_params")
    );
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
    assert_eq!(v["value"]["units_in_file"], json!("mm"));
    // The file is in inches: given mm, that is an error; given inch, or not given (the
    // file's own, M2c.9), it is scaled.
    let e = r
        .invoke(
            &mut ctx,
            "part.import",
            json!({ "path": "p.stp", "units_in_file": "mm" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::IMPORT_FAILED);
    assert!(e.message.contains("set units_in_file to inch"), "{e}");
    assert!(e.message.contains("STL or 3MF"), "{e}");
    for params in [
        json!({ "path": "p.stp", "units_in_file": "inch" }),
        json!({ "path": "p.stp" }),
    ] {
        let v = r.invoke(&mut ctx, "part.import", params).unwrap();
        assert_eq!(
            v["value"]["bbox"]["max"],
            json!([25.4, 50.8, 76.19999999999999])
        );
        assert_eq!(v["value"]["units_in_file"], json!("inch"));
    }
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
    let v = run_step_block("part.step");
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

/// A job whose STEP part is a `.stp` file, in any case, runs like one with a `.step` file: the
/// job names the format, and the loader reads by it.
#[cfg(feature = "step")]
#[test]
fn job_run_reads_an_stp_part_in_any_case() {
    let want = run_step_block("part.step");
    for name in ["part.stp", "PART.STP"] {
        let v = run_step_block(name);
        assert_eq!(v["value"]["report"]["pass"], json!(true), "{name}");
        assert_eq!(v["value"]["files"], want["value"]["files"], "{name}");
    }
}

/// Without the `step` feature (`--no-default-features`), a STEP part is an `unsupported` error
/// that says so and suggests STL or 3MF.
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
