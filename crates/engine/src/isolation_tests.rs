//! A profile's isolation passes through the engine (M5.9): the corpus board runs, reports the
//! V-bit's width with its depth and the narrow gap with its place, and writes one program per
//! tool; without a `verify_part` it is refused at the operation's `isolation`, in words that
//! name what is missing, and nothing is written (the reference does not model isolation bands).

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus board's files in memory, its job after `edit`.
fn host_with(edit: impl Fn(&mut Value)) -> MemHost {
    let dir = root().join("corpus/34-pcb-isolation");
    let host = MemHost::default();
    for f in ["part.dxf", "part.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("board/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    edit(&mut job);
    host.0.borrow_mut().insert(
        "board/job.json".to_owned(),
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
        json!({ "path": "board/job.json", "output": "out.nc" }),
    )
}

fn diagnostics(v: &Value, code: &str) -> Vec<Value> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == code)
        .cloned()
        .collect()
}

#[test]
fn the_board_runs_and_reports_the_width_and_the_gap() {
    let host = host_with(|_| {});
    let v = run(&host).unwrap();
    let width = diagnostics(&v, "cut_width");
    assert_eq!(width.len(), 1, "{width:?}");
    let m = width[0]["message"].as_str().unwrap();
    assert!(m.contains("0.154 mm wide at the top, 0.1 mm deep"), "{m}");
    assert!(m.contains("isolation: 2 passes"), "{m}");
    assert_eq!(
        width[0]["location"]["pointer"],
        "/setups/0/operations/0/kind/profile/isolation"
    );
    let gap = diagnostics(&v, "unreachable");
    assert_eq!(gap.len(), 1, "{gap:?}");
    assert_eq!(gap[0]["severity"], "warning");
    assert!(
        gap[0]["message"].as_str().unwrap().contains("near (10.0"),
        "{gap:?}"
    );
    let files = host.0.borrow();
    assert!(files.contains_key("out.T1.nc") && files.contains_key("out.T2.nc"));
    // The V-bit leaves each loop at feed, straight up to the board's top.
    let v_bit = String::from_utf8(files["out.T1.nc"].clone()).unwrap();
    assert!(v_bit.contains("G1 Z0 F100"), "{v_bit}");
}

#[test]
fn isolation_without_verify_part_is_refused_and_writes_nothing() {
    let host = host_with(|j| {
        j["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("verify_part");
    });
    let before = host.0.borrow().len();
    let e = run(&host).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e:?}");
    assert!(
        e.message.contains(
            "isolation is judged against a verify part; the reference does not model isolation \
             bands"
        ),
        "{}",
        e.message
    );
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p == "/setups/0/operations/0/kind/profile/isolation"),
        "{:?}",
        e.location
    );
    assert_eq!(host.0.borrow().len(), before, "nothing was written");
}
