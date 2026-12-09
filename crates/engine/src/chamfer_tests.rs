//! The `chamfer` kind (M5.5) through the engine: `job.run` plans, links, posts and verifies it
//! against the setup's `verify_part` with the oracle's cone sweep; a bevel wider than the
//! model's is a gouge that blocks; a setup without `verify_part` names what it needs; places
//! the tool does not fit arrive as located `unreachable` warnings; every pass leaves its cut
//! at feed.

use crate::tests::ctx_with;
use crate::*;
use pathcraft_mesh::Mesh;
use serde_json::json;

const JOB: &str = include_str!("../../../corpus/28-chamfered-block/job.json");

fn stl(mesh: &Mesh) -> Vec<u8> {
    pathcraft_mesh::stl::write_binary(mesh)
}

/// The corpus job `28-chamfered-block` with `edit` applied, beside a drawing of `outline`
/// (closed polylines of `(x, y, bulge)`) and the mesh `finished`.
fn files(
    outline: &[Vec<(f64, f64, f64)>],
    finished: &Mesh,
    edit: impl Fn(&mut Value),
) -> Vec<(&'static str, Vec<u8>)> {
    let dxf = crate::corpus_tests::dxf(4, outline, &[]).into_bytes();
    let finished = stl(finished);
    let mut job: Value = serde_json::from_str(JOB).unwrap();
    job["parts"][0]["source"]["sha256"] = json!(sha256::hex(&dxf));
    job["parts"][1]["source"]["sha256"] = json!(sha256::hex(&finished));
    edit(&mut job);
    vec![
        ("j/part.dxf", dxf),
        ("j/part.stl", finished),
        ("j/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn block() -> Vec<Vec<(f64, f64, f64)>> {
    vec![vec![
        (0.0, 0.0, 0.0),
        (60.0, 0.0, 0.0),
        (60.0, 40.0, 0.0),
        (0.0, 40.0, 0.0),
    ]]
}

fn chamfered(width: f64) -> Mesh {
    crate::corpus_tests::chamfered_block(60.0, 40.0, 12.0, width, width)
}

fn call(files: &[(&'static str, Vec<u8>)], id: &str) -> Result<Value, CommandError> {
    let mut ctx = ctx_with(files);
    Registry::new().invoke(&mut ctx, id, json!({ "path": "j/job.json" }))
}

/// Every program must pass the verifier: the block's bevel, cut in two passes, verifies
/// against the chamfered mesh with no gouge and no leftover, the bevel judged on the oracle's
/// 0.01 mm cells; no rapid starts below the stock's top.
#[test]
fn a_chamfer_runs_and_verifies_against_its_finished_shape() {
    let v = call(&files(&block(), &chamfered(2.0), |_| {}), "job.run")
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let r = &v["value"]["report"];
    assert_eq!(r["pass"], json!(true), "{r:#}");
    let m = &r["metrics"];
    assert_eq!(m["max_gouge_mm"], json!(0.0), "{r:#}");
    assert_eq!(m["fine_cell_mm"], json!(0.01), "{r:#}");
    assert!(m["max_leftover_mm"].as_f64().unwrap() <= 0.02, "{r:#}");
    assert_eq!(m["coverage_pct"], json!(100.0), "{r:#}");
    // 2 mm × 2 mm / 2 of bevel along the edges, less the mitres' corners (2³ · 4/3 mm³), less
    // the margins.
    let removed = m["removed_volume_mm3"].as_f64().unwrap();
    let ideal = 2.0 * (2.0 * 60.0 + 2.0 * 40.0) - 32.0 / 3.0;
    assert!(
        removed < ideal && removed > 0.99 * ideal,
        "{removed} of {ideal}"
    );
    assert!(
        !v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == json!("warning")),
        "{:#}",
        v["diagnostics"]
    );
    // Two passes at 1.499 and 2.499 below the top, each left straight up at the plunge feed
    // before its retract.
    let text = v["value"]["files"][0]["text"].as_str().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for depth in ["G1 Z-1.499 F300", "G1 Z-2.499"] {
        assert!(lines.contains(&depth), "{depth}\n{text}");
    }
    let exits: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i] == "G1 Z0 F300")
        .collect();
    assert_eq!(exits.len(), 2, "{text}");
    for i in exits {
        assert_eq!(lines[i + 1], "G0 Z5", "{text}");
    }
}

/// The oracle judges the bevel, not the strategy: against a model with a narrower bevel the
/// same program gouges, and nothing is written. On a block of 24 mm × 16 mm, whose bevels are
/// those of the corpus block on shorter edges.
#[test]
fn a_bevel_wider_than_the_models_is_a_gouge_that_blocks() {
    let outline = vec![vec![
        (0.0, 0.0, 0.0),
        (24.0, 0.0, 0.0),
        (24.0, 16.0, 0.0),
        (0.0, 16.0, 0.0),
    ]];
    let model = |width: f64| crate::corpus_tests::chamfered_block(24.0, 16.0, 12.0, width, width);
    let small = |j: &mut Value| {
        j["setups"][0]["stock"]["shape"]["box"]["max"] = json!([24, 16, 12]);
    };
    let e = call(&files(&outline, &model(1.9), small), "job.run").unwrap_err();
    assert_eq!(e.code, "verification_failed", "{e}");
    let gouges: Vec<&Diagnostic> = e.diagnostics.iter().filter(|d| d.code == "gouge").collect();
    assert!(!gouges.is_empty(), "{:#?}", e.diagnostics);
    // A model with a wider bevel leaves material on it: a warning, and the program passes.
    let v = call(&files(&outline, &model(2.3), small), "job.run").unwrap();
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    let left = v["value"]["report"]["metrics"]["max_leftover_mm"]
        .as_f64()
        .unwrap();
    assert!(left > 0.1 && left < 0.35, "{left}");
}

/// A part derived from a drawing has no bevel: without `verify_part` the run says what it
/// needs, at `verify_part`, and judges nothing against a wrong part.
#[test]
fn a_chamfer_without_verify_part_names_what_it_needs() {
    let files = files(&block(), &chamfered(2.0), |j| {
        j["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("verify_part");
    });
    assert!(call(&files, "job.validate").is_ok());
    let e = call(&files, "job.run").unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert_eq!(
        e.message,
        "operation `chamfer` (chamfer) bevels edges, and the part derived from a drawing has \
         none (vertical walls and flat floors only); set the setup's `verify_part` to an STL, \
         STEP or 3MF model of the finished, chamfered shape"
    );
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some("/setups/0/verify_part".into()),
            line: None,
            column: None
        })
    );
}

/// Where the cone does not fit beside the edge, the plan says so with the place: a notch 2 mm
/// wide in the block's side, which the mill (3 mm wide at its tip offset) passes by.
#[test]
fn places_the_tool_does_not_fit_are_located_warnings() {
    let notched = vec![vec![
        (0.0, 0.0, 0.0),
        (29.0, 0.0, 0.0),
        (29.0, 6.0, 0.0),
        (31.0, 6.0, 0.0),
        (31.0, 0.0, 0.0),
        (60.0, 0.0, 0.0),
        (60.0, 40.0, 0.0),
        (0.0, 40.0, 0.0),
    ]];
    let v = call(
        &files(&notched, &chamfered(2.0), |_| {}),
        "toolpath.generate",
    )
    .unwrap();
    let warnings: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == json!("warning"))
        .collect();
    assert_eq!(warnings.len(), 1, "{:#}", v["diagnostics"]);
    let w = warnings[0];
    assert_eq!(w["code"], json!("unreachable"), "{w}");
    assert_eq!(
        w["location"]["pointer"],
        json!("/setups/0/operations/0/geometry"),
        "{w}"
    );
    let message = w["message"].as_str().unwrap();
    assert!(
        message.starts_with(
            "the tool, 3.000 mm wide at its tip offset, does not fit beside 14.0 mm of edge near ("
        ),
        "{message}"
    );
}

/// A chamfer given an end mill, a bevel its flank cannot cut and a lead-out are errors at
/// their fields through the engine.
#[test]
fn what_a_chamfer_cannot_do_is_an_error_at_its_field() {
    let op = "/setups/0/operations/0";
    let located = |e: &CommandError| -> Vec<(String, Option<String>)> {
        e.diagnostics
            .iter()
            .map(|d| {
                let at = match &d.location {
                    Some(Location::File { pointer, .. }) => pointer.clone(),
                    _ => None,
                };
                (d.code.to_string(), at)
            })
            .collect()
    };
    let e = call(
        &files(&block(), &chamfered(2.0), |j| {
            j["tools"][0]["tool"]["cutter"] = json!({ "kind": "flat", "d": 6 });
        }),
        "job.run",
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_job", "{e}");
    assert_eq!(
        located(&e),
        [("unsupported".to_owned(), Some(format!("{op}/tool")))]
    );
    let e = call(
        &files(&block(), &chamfered(2.0), |j| {
            j["setups"][0]["operations"][0]["linking"] =
                json!({ "lead_out": { "line": { "length": 3 } } });
        }),
        "job.run",
    )
    .unwrap_err();
    assert_eq!(
        located(&e),
        [(
            "unsupported".to_owned(),
            Some(format!("{op}/linking/lead_out"))
        )]
    );
    // The flank of the 12 mm mill with a 2 mm tip is 5 mm high.
    let e = call(
        &files(&block(), &chamfered(2.0), |j| {
            j["setups"][0]["operations"][0]["kind"]["chamfer"]["width"] = json!(4.8);
        }),
        "job.run",
    )
    .unwrap_err();
    assert_eq!(e.code, "invalid_value", "{e}");
    assert_eq!(
        e.location,
        Some(Location::File {
            path: "j/job.json".into(),
            pointer: Some(format!("{op}/kind/chamfer/width")),
            line: None,
            column: None
        })
    );
}

/// A lead-in on the waste side, and a V-bit in place of the chamfer mill: both verify.
#[test]
fn a_lead_in_and_a_v_bit_verify_too() {
    let v = call(
        &files(&block(), &chamfered(2.0), |j| {
            j["setups"][0]["operations"][0]["linking"] =
                json!({ "lead_in": { "arc": { "r": 3 } } });
        }),
        "job.run",
    )
    .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    // A 60° V-bit, sharp, 8 mm: a bevel 1 mm wide is √3 mm deep.
    let deep = 3.0_f64.sqrt();
    let model = crate::corpus_tests::chamfered_block(60.0, 40.0, 12.0, 1.0, deep);
    let v = call(
        &files(&block(), &model, |j| {
            j["tools"][0]["tool"]["cutter"] =
                json!({ "kind": "vbit", "d": 8, "angle": 60, "tip_d": 0 });
            j["tools"][0]["tool"]["shank_d"] = json!(8);
            j["tools"][0]["tool"]["flute_length"] = json!(7);
            j["setups"][0]["operations"][0]["kind"] =
                json!({ "chamfer": { "width": 1, "tip_offset": 1 } });
            j["setups"][0]["operations"][0]["heights"] = json!({});
        }),
        "job.run",
    )
    .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    let m = &v["value"]["report"]["metrics"];
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{m:#}");
    assert_eq!(m["max_gouge_mm"], json!(0.0), "{m:#}");
    assert!(m["max_leftover_mm"].as_f64().unwrap() <= 0.02, "{m:#}");
}
