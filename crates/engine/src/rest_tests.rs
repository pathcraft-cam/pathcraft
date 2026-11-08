//! Rest machining in a pocket (`pocket.rest`, M4.8): a 6 mm rough and a 2 mm rest pass of a
//! square pocket, run through `job.run` and judged by the oracle against the derived part.

use crate::tests::ctx_with;
use crate::*;
use serde_json::json;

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

const DEPTH: f64 = 3.0;

/// The job: the square pocketed 3 mm deep with the 6 mm end mill, then, with `rest`, a 2 mm
/// pocket with `rest: true`.
fn job(rest: bool) -> Value {
    let dxf = square_dxf();
    let hash = sha256::hex(&dxf);
    commands::job::example_job_with(|v| {
        v["tools"].as_array_mut().unwrap().push(json!({
            "id": "flat2",
            "tool": {
                "number": 2, "name": "2 mm flat", "cutter": { "kind": "flat", "d": 2 },
                "flute_length": 8, "shank_d": 3, "stickout": 20, "gauge_length": 60,
                "flutes": 2, "center_cutting": true
            }
        }));
        v["parts"] = json!([{ "id": "plate", "source": { "path": "plate.dxf", "sha256": hash, "format": "dxf" },
            "transform": [[1,0,0,30],[0,1,0,15],[0,0,1,21]] }]);
        let feeds = json!({ "rpm": 18000, "cut": 1200, "plunge": 300 });
        let mut ops = vec![
            json!({ "id": "rough", "tool": "flat6", "kind": { "pocket": {} },
            "heights": { "bottom": -DEPTH }, "feeds": feeds }),
        ];
        if rest {
            ops.push(json!({ "id": "rest", "tool": "flat2", "kind": { "pocket": { "rest": true } },
                "heights": { "bottom": -DEPTH }, "feeds": { "rpm": 24000, "cut": 600, "plunge": 200 } }));
        }
        v["setups"][0]["operations"] = json!(ops);
    })
}

/// The report of `job.run` on `job`.
fn run(job: &Value) -> Value {
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", square_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(job).unwrap()),
    ]);
    let v = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics));
    v["value"].clone()
}

fn metric(v: &Value, name: &str) -> f64 {
    v["report"]["metrics"][name].as_f64().unwrap()
}

/// The M4 exit criterion's shape (the corpus part is M4.12): the rest pass after a 6 mm rough
/// verifies with no error, takes coverage to at least 99.5 % against the 2 mm tool's reach, and
/// removes the corner fillets the rough left down to the 2 mm tool's: (4 − π)·(3² − 1²) mm² over
/// the depth, within 2 %.
#[test]
fn a_rest_pass_after_a_rough_verifies_and_removes_the_analytic_volume() {
    let rough = run(&job(false));
    let both = run(&job(true));
    for v in [&rough, &both] {
        assert_eq!(v["report"]["pass"], json!(true), "{:#}", v["report"]);
        assert_eq!(metric(v, "max_gouge_mm"), 0.0);
    }
    let (c_rough, c_both) = (
        metric(&rough, "coverage_pct"),
        metric(&both, "coverage_pct"),
    );
    let (v_rough, v_both) = (
        metric(&rough, "removed_volume_mm3"),
        metric(&both, "removed_volume_mm3"),
    );
    let pi = std::f64::consts::PI;
    let want_rest = (4.0 - pi) * (9.0 - 1.0) * DEPTH;
    let want_total = (1200.0 - (4.0 - pi)) * DEPTH;
    let rest = v_both - v_rough;
    eprintln!(
        "coverage {c_rough} % -> {c_both} %; removed {v_rough} -> {v_both} mm³ (rest {rest} vs \
         {want_rest}; total vs {want_total})"
    );
    assert!(c_both >= 99.5, "{c_both}");
    assert!(
        (rest - want_rest).abs() <= 0.02 * want_rest,
        "{rest} vs {want_rest}"
    );
    assert!(
        (v_both - want_total).abs() <= 0.02 * want_total,
        "{v_both} vs {want_total}"
    );
    // The rest pass leaves none of the rough's corners as unexpected leftover.
    assert_eq!(
        metric(&both, "max_leftover_mm"),
        0.0,
        "{:#}",
        both["report"]
    );

    // Against the 2 mm tool's reach, the rough alone leaves the corners: the same job verified
    // with the 2 mm file cut down to its tool change (it loads the tool and cuts nothing).
    let files = both["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let text = |i: usize| files[i]["text"].as_str().unwrap().to_owned();
    let t2 = text(1);
    let head: Vec<&str> = t2.lines().take_while(|l| !l.starts_with("G0 X")).collect();
    let idle = format!("{}\nM5\nM9\nG0 Z5\nM30\n", head.join("\n"));
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", square_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(&job(true)).unwrap()),
        ("t1.nc", text(0).into_bytes()),
        ("t2.nc", idle.into_bytes()),
    ]);
    let control = Registry::new()
        .invoke(
            &mut ctx,
            "gcode.verify",
            json!({ "path": "j/job.json", "gcode": ["t1.nc", "t2.nc"], "tools": [1, 2] }),
        )
        .unwrap_or_else(|e| panic!("{e}\n{:#?}", e.diagnostics))["value"]
        .clone();
    assert_eq!(control["report"]["counts"].get("unknown_tool"), None);
    let c_control = metric(&control, "coverage_pct");
    eprintln!("coverage without the rest pass, against the 2 mm tool's reach: {c_control} %");
    assert!(c_control < c_both, "{c_control} vs {c_both}");
    assert!(metric(&control, "max_leftover_mm") > 1.0);
}

/// Without an enabled operation before it, a rest pocket is an error at its `rest` field.
#[test]
fn a_rest_pocket_first_in_its_setup_is_an_error() {
    let mut j = job(true);
    j["setups"][0]["operations"][0]["enabled"] = json!(false);
    let mut ctx = ctx_with(&[
        ("j/plate.dxf", square_dxf()),
        ("j/job.json", serde_json::to_vec_pretty(&j).unwrap()),
    ]);
    let e = Registry::new()
        .invoke(&mut ctx, "job.run", json!({ "path": "j/job.json" }))
        .unwrap_err();
    let text = format!("{e} {:?}", e.diagnostics);
    assert!(text.contains("no enabled operation"), "{text}");
    assert!(text.contains("rest"), "{text}");
}
