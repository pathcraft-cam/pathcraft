//! `56-ruler-marks` out of focus is blocked (M2m.14, D159): the ruler's tick marks are burnt by
//! a laser line projected onto the bar's slope and top, and the program is judged against that
//! surface. The golden program, which `corpus_tests::goldens_match` keeps equal to what
//! `job.run` writes, verifies through `gcode.verify`; with its focus 2 mm above the surface,
//! 2 mm below it, or one burning move off by 2 mm, it is blocked as `focus_off_surface`
//! against the job's `focus_tolerance` (0.3 mm).

use super::*;
use crate::corpus_tests::root;
use crate::laser_projected_tests::shifted;
use crate::tests::MemHost;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-dc-laser-400x400.json");
const GOLDEN: &str = "tests/golden/56-ruler-marks/expected.nc";

/// Verifies `program` as the `marks` setup's of the ruler's job.
fn verify(program: &str) -> Value {
    let dir = root().join("corpus/55-ruler");
    let host = MemHost::default();
    for f in ["job.json", "part.dxf", "part.stl"] {
        host.0
            .borrow_mut()
            .insert(format!("ruler/{f}"), std::fs::read(dir.join(f)).unwrap());
    }
    host.0
        .borrow_mut()
        .insert("ruler/marks.nc".to_owned(), program.as_bytes().to_vec());
    let m = Machine::from_json(MACHINE).unwrap();
    let mut ctx = Ctx::new(Box::new(host), BTreeMap::from([(m.id.clone(), m)]));
    Registry::new()
        .invoke(
            &mut ctx,
            "gcode.verify",
            json!({ "gcode": ["ruler/marks.nc"], "path": "ruler/job.json", "setup": "marks" }),
        )
        .unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics))
}

/// The codes of a result's blocking findings.
fn blocks(v: &Value) -> Vec<String> {
    v["value"]["report"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["severity"] == "block")
        .map(|f| f["code"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_rulers_marks_out_of_focus_are_blocked() {
    let program = std::fs::read_to_string(root().join(GOLDEN)).unwrap();
    // The burning moves with a Z word: the eleven ticks up the slope (the long ones in two
    // moves to the slope's top); the middle one is "one mark off".
    let (_, n) = shifted(&program, 0.0, |_| false);
    assert!(n >= 11, "{n}");
    let one = n / 2;
    let same = verify(&program);
    assert_eq!(same["value"]["pass"], json!(true), "{same:#}");
    assert_eq!(blocks(&same), Vec::<String>::new());
    for (name, text) in [
        ("2 mm high", shifted(&program, 2.0, |_| true).0),
        ("2 mm low", shifted(&program, -2.0, |_| true).0),
        ("one mark off", shifted(&program, 2.0, |k| k == one).0),
    ] {
        assert_ne!(text, program, "{name}: nothing changed");
        let v = verify(&text);
        assert_eq!(v["value"]["pass"], json!(false), "{name}: {v:#}");
        assert!(
            blocks(&v).iter().any(|c| c == "focus_off_surface"),
            "{name}: {:?}",
            blocks(&v)
        );
    }
}
