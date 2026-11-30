//! `engrave` through the engine (M5.3): the corpus plate's job runs, reports the cut width and
//! writes one program per tool; without a `verify_part` it is refused at the operation, in
//! words that name what is missing, and nothing is written (the reference derives no part for
//! an engraving); a pointed engraver cuts a narrower line than the model's V-bit, which is
//! leftover, never a gouge.

use super::*;
use crate::corpus_tests::root;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The corpus plate's files in memory, its job after `edit`.
fn host_with(edit: impl Fn(&mut Value)) -> MemHost {
    let dir = root().join("corpus/23-engrave-plate");
    let host = MemHost::default();
    for f in ["part.dxf", "part.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("plate/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    let mut job: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("job.json")).unwrap()).unwrap();
    job.as_object_mut().unwrap().remove("$schema");
    edit(&mut job);
    host.0.borrow_mut().insert(
        "plate/job.json".to_owned(),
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
        json!({ "path": "plate/job.json", "output": "out.nc" }),
    )
}

fn widths(v: &Value) -> Vec<String> {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "cut_width")
        .map(|d| {
            assert_eq!(d["severity"], "info");
            d["message"].as_str().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn the_engraved_plate_runs_and_reports_its_cut_widths() {
    let host = host_with(|_| {});
    let v = run(&host).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    assert_eq!(
        widths(&v),
        [
            "tool T1 (90 degree V-bit, 6.35 mm, a V-bit) cuts a line 0.4 mm wide at the top, \
             0.2 mm deep (0 mm at the tip, 90° included angle)",
            "tool T2 (1 mm flat end mill, a flat end mill) cuts a line 1 mm wide at the top, \
             0.5 mm deep",
        ]
    );
    let files = host.0.borrow();
    let v_bit = String::from_utf8(files["out.T1.nc"].clone()).unwrap();
    // Open curves as drawn, the arc as an arc, and the V-bit fed up out of every line.
    assert!(
        v_bit
            .contains("G1 Z-0.2 F150\nG1 X14 Y20 F600\nG1 X22 Y8\nG1 X30 Y20\nG1 Z0 F150\nG0 Z5\n"),
        "{v_bit}"
    );
    assert!(
        v_bit.contains("G3 X48 Y20 I0 J12 F600\nG1 X54\nG1 Z0 F150\n"),
        "{v_bit}"
    );
    // The end mill's frame in two passes, each ending at its depth.
    let flat = String::from_utf8(files["out.T2.nc"].clone()).unwrap();
    assert!(
        flat.contains("G1 Z-0.25 F100") && flat.contains("G1 Z-0.5 F100"),
        "{flat}"
    );
    assert!(!flat.contains("G1 Z0"), "{flat}");
}

#[test]
fn an_engraving_without_verify_part_is_refused_and_writes_nothing() {
    let host = host_with(|j| {
        j["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("verify_part");
    });
    let before = host.0.borrow().len();
    let e = run(&host).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e:?}");
    assert_eq!(
        e.message,
        "operation `lines` is an engraving, and no part to verify an engraving against can be \
         derived from a drawing yet; set the setup's `verify_part` to an STL, STEP or 3MF model \
         of the engraved shape. Without a part to verify against no G-code is written"
    );
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. })
            if p == "/setups/0/operations/0/kind"),
        "{:?}",
        e.location
    );
    assert_eq!(host.0.borrow().len(), before, "nothing was written");

    // A disabled engraving asks for nothing: the other operations' part is derived as before.
    let host = host_with(|j| {
        j["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("verify_part");
        j["setups"][0]["operations"][0]["enabled"] = json!(false);
        j["setups"][0]["operations"][1]["kind"] = json!({ "profile": { "side": "on" } });
    });
    let v = run(&host).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
}

/// A pointed 30° engraver in the V-bit's place: its line is 0.107 mm wide, inside the model's
/// 0.4 mm grooves, so nothing is gouged (the material it leaves in them is leftover, a
/// warning) and the run says how wide it cut.
#[test]
fn an_engraver_engraves() {
    let host = host_with(|j| {
        j["tools"][0]["tool"]["cutter"] =
            json!({ "kind": "engraver", "d": 3.175, "angle": 30, "tip_flat": 0 });
        j["tools"][0]["tool"]["shank_d"] = json!(3.175);
        j["tools"][0]["tool"]["name"] = json!("30 degree engraver");
        j["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "curves": [0] });
        j["setups"][0]["operations"][1]["enabled"] = json!(false);
    });
    let v = run(&host).unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    assert_eq!(v["value"]["report"]["pass"], json!(true));
    assert_eq!(v["value"]["report"]["metrics"]["max_gouge_mm"], json!(0.0));
    assert_eq!(
        widths(&v),
        [
            "tool T1 (30 degree engraver, an engraver) cuts a line 0.107 mm wide at the top, \
          0.2 mm deep (0 mm at the tip, 30° included angle)"
        ]
    );
}
