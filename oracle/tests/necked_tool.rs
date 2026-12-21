//! Issue #41: a necked end mill (its shank narrower than its cutter) is refused as
//! `unsupported` until the stock models give its neck a radius of its own. Judged as a cutter
//! reaching up without end, it removed the stock above its flutes that nothing cut, and a later
//! rapid into that stock passed. A thread mill's neck is modelled (`neck_d`, oracle.md §2c),
//! and a tool whose shank is as wide as its cutter is judged as before.

mod common;
use common::*;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_sequence;

fn file(tool: u32, body: &[&str]) -> ProgramFile {
    let mut l = vec![
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "M3 S18000",
    ];
    l.extend_from_slice(body);
    l.extend_from_slice(&["G0 Z30", "M5", "M30"]);
    ProgramFile {
        name: format!("T{tool}"),
        tool: Some(tool),
        text: (l.join("\n") + "\n").into_bytes(),
    }
}

/// The reproducer of #41: a 2 mm slot to Z0 (T2), the 6 mm cutter on a `shank` mm neck with 2 mm
/// flutes along it (T1), then a 6 mm rapid down into the slot (T3).
fn run(shank: f64) -> Report {
    let mut inp = input(
        box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, -1.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.expect.clearance = Clearance::Plane { z: 15.0 };
    inp.start = v(0.0, 0.0, 30.0);
    inp.resolution.cell = 0.5;
    inp.tools.insert(2, flat_tool(2, 2.0));
    inp.tools.insert(3, flat_tool(3, 6.0));
    if let Some(t) = inp.tools.get_mut(&1) {
        t.flute_length = 2.0;
        t.shank_d = shank;
    }
    let files = [
        file(2, &["G0 X-5 Y0", "G1 Z0 F300", "G1 X45 F1000"]),
        file(1, &["G0 X-5 Y0", "G1 Z0 F300", "G1 X45 F1000"]),
        file(3, &["G0 X20 Y0", "G0 Z5"]),
    ];
    verify_sequence(&files, &inp)
}

/// The necked tool is `unsupported`, naming it and the issue: the program no longer passes.
#[test]
fn a_necked_end_mill_is_unsupported() {
    let r = run(2.0);
    assert!(!r.pass, "{:?}", r.findings);
    let f: Vec<_> = r.with_code(code::UNSUPPORTED).collect();
    assert_eq!(f.len(), 1, "{:?}", r.findings);
    assert!(
        f[0].message.contains("T1") && f[0].message.contains("#41"),
        "{}",
        f[0].message
    );
}

/// With the shank as wide as the cutter the tool is judged as before: its 6 mm slot is cut the
/// whole way up, and the rapid into it passes.
#[test]
fn a_shank_as_wide_as_the_cutter_is_judged_as_before() {
    let r = run(6.0);
    assert_eq!(r.count(code::UNSUPPORTED), 0, "{:?}", r.findings);
    assert_eq!(r.count(code::RAPID_CONTACT), 0, "{:?}", r.findings);
}

/// A cone cutter whose body is wider than its shank (a V-bit Ø 12.7 on a 6.35 mm shank, as the
/// V-carving corpus uses) is not refused: the stopgap covers end mills (#41 keeps cones for the
/// full model).
#[test]
fn a_v_bit_wider_than_its_shank_is_not_refused() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    if let Some(t) = inp.tools.get_mut(&1) {
        t.cutter = pathcraft_tool::Cutter::Vbit {
            d: 12.7,
            angle: 90.0,
            tip_d: 0.0,
        };
        t.shank_d = 6.35;
    }
    let l = program(&[
        "G0 X5 Y5".to_owned(),
        "G1 Z-1 F300".to_owned(),
        "G1 X15 F800".to_owned(),
    ]);
    let r = pathcraft_oracle::verify(&text(&l), &inp);
    assert_eq!(r.count(code::UNSUPPORTED), 0, "{:?}", r.findings);
}
