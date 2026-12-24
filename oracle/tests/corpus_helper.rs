//! The corpus helper (`corpus/mod.rs`) on synthetic corpora in a temporary directory: a job of
//! two setups run by two parts (one naming the other's job as `../<part>/job.json`), a rotary
//! setup on cylinder stock, which the helper leaves out and names, and cylinder stock on a
//! table setup, which it reads as the box the cylinder spans.

mod common;
mod corpus;
use common::*;
use corpus::*;
use pathcraft_oracle::StockShape;
use std::path::Path;
use std::path::PathBuf;

/// A fresh directory for one synthetic corpus.
fn scratch(what: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "pathcraft-oracle-corpus-helper-{what}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const TOOL: &str = r#"{ "id": "flat6", "tool": { "number": 1, "name": "6 mm flat",
    "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20, "shank_d": 6, "stickout": 30,
    "gauge_length": 70, "flutes": 2, "center_cutting": true } }"#;

const FACING: &str = r#"[{ "id": "face", "tool": "flat6", "kind": { "facing": {} },
    "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 } }]"#;

fn setup(id: &str, stock: &str, origin: &str, extra: &str) -> String {
    format!(
        r#"{{ "id": "{id}", "stock": {{ "shape": {stock}, "material": "aluminium" }},
        "wcs": {{ "register": "G54", "origin": {origin} }}{extra}, "operations": {FACING} }}"#
    )
}

fn job(machine: &str, setups: &[String]) -> String {
    format!(
        r#"{{ "schema": "pathcraft.job/1", "meta": {{ "name": "synthetic" }},
        "machine": {{ "ref": {{ "id": "{machine}" }} }}, "tools": [{TOOL}],
        "parts": [], "setups": [{}] }}"#,
        setups.join(", ")
    )
}

/// A part `name` of the corpus at `root`: its `expect.json` and one golden program.
fn part(root: &Path, name: &str, expect: &str, job: Option<&str>) {
    let dir = root.join("corpus").join(name);
    write(&dir.join("expect.json"), expect);
    if let Some(j) = job {
        write(&dir.join("job.json"), j);
    }
    write(
        &root.join("tests/golden").join(name).join("expected.nc"),
        "G21\nG90\nM30\n",
    );
}

const CORNER: &str = r#"{ "stock_corner": { "x": "min", "y": "min", "z": "top" } }"#;

/// Two setups of one job: each part gets the stock of the setup its `expect.json` names.
#[test]
fn each_part_of_a_job_of_two_setups_gets_its_setups_stock() {
    let root = scratch("two-setups");
    let j = job(
        "generic-grbl-300x300",
        &[
            setup(
                "first",
                r#"{ "box": { "min": [0, 0, 0], "max": [40, 30, 10] } }"#,
                CORNER,
                "",
            ),
            setup(
                "second",
                r#"{ "box": { "min": [0, 0, 0], "max": [64, 20, 8] } }"#,
                CORNER,
                "",
            ),
        ],
    );
    part(
        &root,
        "01-first",
        r#"{ "job": "job.json", "setup": "first" }"#,
        Some(&j),
    );
    part(
        &root,
        "02-second",
        r#"{ "job": "../01-first/job.json", "setup": "second" }"#,
        None,
    );
    let jobs = corpus_jobs_in(&root);
    let stock: Vec<(String, StockShape)> = jobs
        .iter()
        .map(|j| (j.name.clone(), j.input.stock))
        .collect();
    assert_eq!(
        stock,
        vec![
            (
                "01-first".to_owned(),
                StockShape::Box {
                    min: v(0.0, 0.0, -10.0),
                    max: v(40.0, 30.0, 0.0)
                }
            ),
            (
                "02-second".to_owned(),
                StockShape::Box {
                    min: v(0.0, 0.0, -8.0),
                    max: v(64.0, 20.0, 0.0)
                }
            ),
        ]
    );
    assert!(rotary_corpus_parts_in(&root).is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

/// A job of two setups whose part names none is refused by name, never read as its first.
#[test]
#[should_panic(expected = "a job of 2 setups, and expect.json names none")]
fn a_part_of_a_job_of_two_setups_must_name_its_setup() {
    let root = scratch("no-setup");
    let b = r#"{ "box": { "min": [0, 0, 0], "max": [40, 30, 10] } }"#;
    let j = job(
        "generic-grbl-300x300",
        &[setup("a", b, CORNER, ""), setup("b", b, CORNER, "")],
    );
    part(&root, "01-a", r#"{ "job": "job.json" }"#, Some(&j));
    corpus_jobs_in(&root);
}

/// A job path that leaves the corpus is refused, as xtask refuses it.
#[test]
fn a_job_path_stays_in_the_corpus() {
    let root = Path::new("/r");
    assert_eq!(
        corpus_job(root, "48-inlay-plug", "../47-inlay-pocket/job.json"),
        Ok(root.join("corpus/47-inlay-pocket/job.json"))
    );
    assert_eq!(
        corpus_job(root, "01-block", "job.json"),
        Ok(root.join("corpus/01-block/job.json"))
    );
    for bad in [
        "../../job.json",
        "../47-inlay-pocket/../../x/job.json",
        "../47-inlay-pocket/expect.json",
        "/etc/job.json",
        "sub/job.json",
        "..",
        "",
    ] {
        assert!(corpus_job(root, "48-inlay-plug", bad).is_err(), "{bad}");
    }
}

/// A rotary setup on cylinder stock is left out of the jobs and named; cylinder stock on a
/// table setup is the box the cylinder spans, in the WCS.
#[test]
fn rotary_setups_are_named_and_table_cylinders_are_boxes() {
    let root = scratch("cylinder");
    let cylinder =
        r#"{ "cylinder": { "axis": [1, 0, 0], "center": [4, 0, 0], "radius": 4, "length": 8 } }"#;
    let rotary = job(
        "generic-linuxcnc-4axis-400x300",
        &[setup(
            "bar",
            cylinder,
            r#"{ "explicit": [0, 0, 0] }"#,
            r#", "workholding": { "rotary": { "joint": "A" } }, "clearance": { "cylinder": {} }"#,
        )],
    );
    part(
        &root,
        "01-rotary-bar",
        r#"{ "job": "job.json" }"#,
        Some(&rotary),
    );
    let table = job(
        "generic-grbl-300x300",
        &[setup("top", cylinder, CORNER, "")],
    );
    part(
        &root,
        "02-table-bar",
        r#"{ "job": "job.json" }"#,
        Some(&table),
    );
    assert_eq!(rotary_corpus_parts_in(&root), vec!["01-rotary-bar"]);
    let jobs = corpus_jobs_in(&root);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].name, "02-table-bar");
    // The bar spans X 0..8, Y and Z −4..4; the WCS origin is its corner at X0 Y−4 Z4.
    assert_eq!(
        jobs[0].input.stock,
        StockShape::Box {
            min: v(0.0, 0.0, -8.0),
            max: v(8.0, 8.0, 0.0)
        }
    );
    std::fs::remove_dir_all(&root).unwrap();
}
