//! The machine library (M5.27): every machine of `machines/` runs a corpus job end to end, from
//! the drawing to a program its own controller's post writes and the oracle passes. The job is
//! `corpus/07-pocket-rect` (an 80 × 60 × 15 mm stock, which fits every machine's travel from
//! its `wcs_hint`) with its machine swapped and its spindle speed and feeds brought into the
//! machine's ranges; nothing else changes. The format checks of the library are in
//! `crates/job/tests/machines.rs`.

use super::*;
use crate::tests::MemHost;
use serde_json::json;

const DIR: &str = "corpus/07-pocket-rect";

/// The corpus pocket job for `m`: its machine, and the operation's speed and feeds clamped to
/// the machine's spindle range and feed limits.
fn job_for(m: &Machine) -> Value {
    let text =
        std::fs::read_to_string(crate::corpus_tests::root().join(DIR).join("job.json")).unwrap();
    let mut job: Value = serde_json::from_str(&text).unwrap();
    job["machine"] = json!({ "ref": { "id": m.id } });
    let feeds = &mut job["setups"][0]["operations"][0]["feeds"];
    let clamp = |v: &Value, lo: f64, hi: f64| json!(v.as_f64().unwrap().clamp(lo, hi));
    feeds["rpm"] = clamp(&feeds["rpm"], m.spindle.min_rpm, m.spindle.max_rpm);
    feeds["cut"] = clamp(&feeds["cut"], 1.0, m.feeds.max_cut);
    feeds["plunge"] = clamp(&feeds["plunge"], 1.0, m.feeds.max_plunge);
    job
}

/// `job.run` of `job` (for machine `id`) beside the corpus drawing, with `machines` as the library.
fn run(machines: &BTreeMap<String, Machine>, id: &str, job: &Value) -> Result<Value, CommandError> {
    let part = std::fs::read(crate::corpus_tests::root().join(DIR).join("part.dxf")).unwrap();
    let path = format!("{DIR}/{id}.json");
    let host = MemHost::default();
    host.0.borrow_mut().insert(format!("{DIR}/part.dxf"), part);
    host.0
        .borrow_mut()
        .insert(path.clone(), serde_json::to_vec_pretty(job).unwrap());
    let mut ctx = Ctx::new(Box::new(host), machines.clone());
    Registry::new().invoke(&mut ctx, "job.run", json!({ "path": path }))
}

#[test]
fn every_library_machine_runs_a_corpus_job_to_a_verified_program() {
    let machines = crate::corpus_tests::ctx().machines;
    assert!(machines.len() >= 8, "{} machines", machines.len());
    for m in machines.values() {
        let job = job_for(m);
        let rpm = job["setups"][0]["operations"][0]["feeds"]["rpm"]
            .as_f64()
            .unwrap();
        let v = run(&machines, &m.id, &job)
            .unwrap_or_else(|e| panic!("{}: {e}\n{:?}", m.id, e.diagnostics));
        let value = &v["value"];
        assert_eq!(value["report"]["pass"], json!(true), "{}: {value}", m.id);
        assert_eq!(value["dialect"], json!(m.controller.dialect), "{}", m.id);
        let files = value["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{}: one tool, one file", m.id);
        let text = files[0]["text"].as_str().unwrap();
        assert!(text.contains(&format!("M3 S{rpm}")), "{}:\n{text}", m.id);
        assert!(text.ends_with("M30\n"), "{}:\n{text}", m.id);
    }
}

/// The first machine of the library is the one a new job in the desktop app is for until the
/// user chooses another (`ui-egui`, and the scripted UI test that builds the corpus pocket job
/// from a new job): the library's ids keep `generic-grbl-300x300` first.
#[test]
fn the_first_library_machine_is_the_corpus_router() {
    let machines = crate::corpus_tests::ctx().machines;
    assert_eq!(
        machines.keys().next().map(String::as_str),
        Some("generic-grbl-300x300")
    );
}

/// A job past a machine's travel is an error naming the axis, not a program: the pocket job on
/// the smallest router with its WCS origin 250 mm along X, where the 80 mm stock ends 30 mm past
/// the 300 mm travel.
#[test]
fn a_job_past_the_smallest_machines_travel_is_an_error() {
    let mut machines = crate::corpus_tests::ctx().machines;
    let id = "generic-grbl-dc-300x180";
    let m = machines.get_mut(id).unwrap();
    m.wcs_hint
        .insert(pathcraft_job::WcsRegister::G54, [250.0, 90.0, -25.0]);
    let job = job_for(m);
    let e = run(&machines, id, &job).unwrap_err();
    assert_eq!(e.code, "envelope", "{e}");
    assert!(
        e.message.contains("joint X") && e.message.contains("outside -250 to 50"),
        "{e}"
    );
    assert_eq!(
        e.location,
        Some(Location::Op {
            op_id: "pocket".into()
        })
    );
}
