//! A pocket skips the top levels the setup's earlier operations cleared (`strategy::pocket`,
//! `Cleared`): `corpus/12-nested-pockets` through `job.run`, judged by the oracle.

use crate::corpus_tests::ctx;
use crate::*;
use serde_json::json;

/// `corpus/12-nested-pockets` (the rectangle to −3, then the circle in it to −8), its part's
/// path made relative to the repository root, the outer pocket's bottom at `outer` and the
/// inner one's at `inner`.
fn job(outer: f64, inner: f64) -> Value {
    let name = "12-nested-pockets";
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus")
            .join(name)
            .join("job.json"),
    )
    .unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    let source = &mut job["parts"][0]["source"]["path"];
    *source = json!(format!("corpus/{name}/{}", source.as_str().unwrap()));
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    assert_eq!(
        (&ops[0]["id"], &ops[1]["id"]),
        (&json!("outer"), &json!("inner"))
    );
    ops[0]["heights"]["bottom"] = json!(outer);
    ops[1]["heights"]["bottom"] = json!(inner);
    job
}

fn run(job: &Value) -> Value {
    Registry::new()
        .invoke(&mut ctx(), "job.run", json!({ "job": job }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))
}

fn with_code<'a>(out: &'a Value, code: &str) -> Vec<&'a Value> {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == json!(code))
        .collect()
}

fn moves(out: &Value) -> u64 {
    out["value"]["report"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["moves"].as_u64().unwrap())
        .sum()
}

/// The corpus job: the inner pocket skips its two levels above the outer floor, the oracle
/// passes with no finding, and the program is shorter than the one whose outer pocket stops at
/// −1, which leaves the inner pocket every level (nothing above −1.333 was cleared).
#[test]
fn the_inner_pocket_skips_the_levels_the_outer_one_cleared() {
    let out = run(&job(-3.0, -8.0));
    let report = &out["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report:#}");
    assert!(with_code(&out, "nothing_to_cut").is_empty());
    let notes = with_code(&out, "cleared_levels");
    assert_eq!(notes.len(), 1, "{:#}", out["diagnostics"]);
    assert_eq!(notes[0]["severity"], json!("info"));
    assert!(
        notes[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("region 0: 2 of 6 levels skipped (z = -1.333, -2.667)"),
        "{}",
        notes[0]
    );

    let shallow = run(&job(-1.0, -8.0));
    assert_eq!(shallow["value"]["report"]["pass"], json!(true));
    assert!(with_code(&shallow, "cleared_levels").is_empty());
    assert!(moves(&out) < moves(&shallow));
}

/// An inner pocket the outer one already cleared to its bottom cuts nothing: a warning, not an
/// error, and `job.run` still writes the verified program of the outer pocket.
#[test]
fn a_pocket_the_earlier_one_cleared_warns_and_the_job_still_runs() {
    let out = run(&job(-3.0, -2.0));
    assert_eq!(out["value"]["report"]["pass"], json!(true), "{out:#}");
    let warnings = with_code(&out, "nothing_to_cut");
    assert_eq!(warnings.len(), 1, "{:#}", out["diagnostics"]);
    assert_eq!(warnings[0]["severity"], json!("warning"));
    assert!(moves(&out) > 0);
    let files = out["value"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0]["text"].as_str().unwrap().contains("G1 "));
}
