//! The corpus helper (`corpus/mod.rs`) on synthetic corpora in a temporary directory: a job of
//! two setups run by two parts (one naming the other's job as `../<part>/job.json`), a rotary
//! setup on cylinder stock, which the helper leaves out and names, and the check that the
//! rotary parts are the listed ones, both ways.

mod common;
mod corpus;
use common::*;
use corpus::*;
use pathcraft_oracle::StockShape;
use std::path::Path;
use std::path::PathBuf;

/// A fresh directory for one synthetic corpus, removed when the guard drops (a panicking
/// test included).
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(what: &str) -> Scratch {
    let d = std::env::temp_dir().join(format!(
        "pathcraft-oracle-corpus-helper-{what}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Scratch(d)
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
    let dir = scratch("two-setups");
    let root = &dir.0;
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
        root,
        "01-first",
        r#"{ "job": "job.json", "setup": "first" }"#,
        Some(&j),
    );
    part(
        root,
        "02-second",
        r#"{ "job": "../01-first/job.json", "setup": "second" }"#,
        None,
    );
    let jobs = corpus_jobs_in(root);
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
    assert!(rotary_corpus_parts_in(root).is_empty());
}

/// A job of two setups whose part names none is refused by name, never read as its first.
#[test]
#[should_panic(expected = "a job of 2 setups, and expect.json names none")]
fn a_part_of_a_job_of_two_setups_must_name_its_setup() {
    let dir = scratch("no-setup");
    let root = &dir.0;
    let b = r#"{ "box": { "min": [0, 0, 0], "max": [40, 30, 10] } }"#;
    let j = job(
        "generic-grbl-300x300",
        &[setup("a", b, CORNER, ""), setup("b", b, CORNER, "")],
    );
    part(root, "01-a", r#"{ "job": "job.json" }"#, Some(&j));
    corpus_jobs_in(root);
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

/// The corpus at `root`: a rotary setup on cylinder stock (`01-rotary-bar`) and a table setup
/// (`02-table-plate`).
fn rotary_and_table(root: &Path) {
    let rotary = job(
        "generic-linuxcnc-4axis-400x300",
        &[setup(
            "bar",
            r#"{ "cylinder": { "axis": [1, 0, 0], "center": [4, 0, 0], "radius": 4, "length": 8 } }"#,
            r#"{ "explicit": [0, 0, 0] }"#,
            r#", "workholding": { "rotary": { "joint": "A" } }, "clearance": { "cylinder": {} }"#,
        )],
    );
    part(
        root,
        "01-rotary-bar",
        r#"{ "job": "job.json" }"#,
        Some(&rotary),
    );
    let table = job(
        "generic-grbl-300x300",
        &[setup(
            "top",
            r#"{ "box": { "min": [0, 0, 0], "max": [40, 30, 10] } }"#,
            CORNER,
            "",
        )],
    );
    part(
        root,
        "02-table-plate",
        r#"{ "job": "job.json" }"#,
        Some(&table),
    );
}

/// A rotary setup on cylinder stock is left out of the jobs and named.
#[test]
fn a_rotary_setup_is_named_and_left_out() {
    let dir = scratch("rotary");
    let root = &dir.0;
    rotary_and_table(root);
    assert_eq!(rotary_corpus_parts_in(root), vec!["01-rotary-bar"]);
    let jobs = corpus_jobs_in(root);
    let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, vec!["02-table-plate"]);
    // Listed, and a listed part this tree does not have, pass.
    check_rotary_parts_in(root, &["01-rotary-bar", "99-not-here"]);
}

/// A rotary part the list does not name fails the check.
#[test]
#[should_panic(expected = "01-rotary-bar: a rotary corpus part the corpus tests do not list")]
fn an_unlisted_rotary_part_fails_the_check() {
    let dir = scratch("unlisted");
    rotary_and_table(&dir.0);
    check_rotary_parts_in(&dir.0, &[]);
}

/// A listed part in the tree that is not rotary fails the check.
#[test]
#[should_panic(expected = "02-table-plate: listed in corpus::ROTARY_PARTS, but not a rotary setup")]
fn a_listed_part_that_is_not_rotary_fails_the_check() {
    let dir = scratch("listed");
    rotary_and_table(&dir.0);
    check_rotary_parts_in(&dir.0, &["01-rotary-bar", "02-table-plate"]);
}
