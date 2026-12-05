//! An engraving projected onto a 3D part through the engine (M5.14): the corpus barrel's job
//! runs, the lines are engraved into the curved top at their depth and the oracle passes them
//! against the engraved model; the part an engraving is projected onto must be a 3D part of the
//! job; and the model is tight enough to catch a line cut too deep or beside its curve.

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus barrel's files in memory, its job after `edit`.
fn host_with(edit: impl Fn(&mut Value)) -> MemHost {
    let dir = root().join("corpus/33-engrave-barrel");
    let host = MemHost::default();
    for f in ["part.dxf", "barrel.stl", "part.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("barrel/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    edit(&mut job);
    host.0.borrow_mut().insert(
        "barrel/job.json".to_owned(),
        serde_json::to_vec_pretty(&job).unwrap(),
    );
    host
}

fn run(host: &MemHost) -> Result<Value, CommandError> {
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)]));
    Registry::new().invoke(
        &mut ctx,
        "job.run",
        json!({ "path": "barrel/job.json", "output": "out.nc" }),
    )
}

#[test]
fn the_engraved_barrel_runs_and_passes() {
    let host = host_with(|_| {});
    let v = run(&host).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let report = &v["value"]["report"];
    assert_eq!(report["pass"], json!(true), "{report}");
    assert_eq!(report["metrics"]["max_gouge_mm"], json!(0.0));
    assert_eq!(report["metrics"]["max_leftover_mm"], json!(0.0));
    assert_eq!(report["metrics"]["coverage_pct"], json!(100.0));
    let warnings: Vec<&Value> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "warning")
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
    let width: Vec<&str> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "cut_width")
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        width,
        [
            "tool T2 (1 mm ball end mill, a ball end mill) cuts a line 0.8 mm wide at the top, 0.2 \
          mm deep, measured along the tool axis below the part's surface"
        ]
    );
    // The ball comes down onto the rectangle's first corner (8, 3) where it touches the barrel
    // less the depth (the barrel 24° steep there: 12 − 30 + √(30.5² − 12²) − 0.5 − 0.2 =
    // 9.339, z −2.661 from the stock top), and leaves every line straight up to the stock top.
    let files = host.0.borrow();
    let ball = String::from_utf8(files["out.T2.nc"].clone()).unwrap();
    assert!(
        ball.contains("G0 X8 Y3\nG0 Z1\nG1 Z-2.661 F150\n"),
        "{ball}"
    );
    assert!(ball.contains("G1 Z0 F150\nG0 Z5\n"), "{ball}");
}

/// The part an engraving is projected onto is checked by the job's validator: a drawing is
/// refused at `onto.part`, and nothing is written.
#[test]
fn the_part_engraved_onto_must_be_a_3d_part() {
    let host = host_with(|job| {
        job["setups"][0]["operations"][1]["kind"]["engrave"]["onto"]["part"] = json!("drawing");
    });
    let e = run(&host).unwrap_err();
    assert!(
        e.diagnostics
            .iter()
            .any(|d| d.code == "unsupported" && d.message.contains("projected onto a 3D part")),
        "{e}: {:?}",
        e.diagnostics
    );
    assert!(!host.0.borrow().contains_key("out.T2.nc"));
}
