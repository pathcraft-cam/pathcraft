//! The thread mill (M5.43's `Cutter::ThreadMill`) before M5.42: the oracle does not sweep a
//! tooth on a narrower neck yet (oracle.md §2c, proposed), so it refuses the tool by name and a
//! program that loads one blocks instead of being judged with the wrong shape.

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// A single-form M6×1 internal thread mill: a 60° tooth of 4.8 mm crest on a 3.2 mm neck.
fn thread_mill(number: u32) -> Tool {
    Tool {
        number,
        name: format!("thread mill T{number}"),
        cutter: Cutter::ThreadMill {
            d: 4.8,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 3.2,
            neck_len: 12.0,
        },
        measured_d: None,
        flute_length: 1.0,
        shank_d: 6.0,
        stickout: 20.0,
        gauge_length: 40.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: None,
        holder: vec![],
    }
}

#[test]
fn the_oracle_refuses_a_thread_mill_by_name() {
    let e = ToolModel::from_tool(&thread_mill(1)).unwrap_err();
    assert!(e.contains("thread mill"), "{e}");
    assert!(e.contains("not supported"), "{e}");
}

#[test]
fn a_program_with_a_thread_mill_blocks() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.tools.insert(1, thread_mill(1));
    // A helix of one 1 mm pitch in a hole at (10, 10), as a thread would be cut.
    let body: Vec<String> = [
        "G0 X10 Y10",
        "G0 Z1",
        "G1 Z-3 F300",
        "G1 X10.6 F300",
        "G3 X10.6 Y10 Z-2 I-0.6 J0 F300",
        "G1 X10",
        "G0 Z5",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let r = verify(&text(&program(&body)), &inp);
    assert!(!r.pass);
    assert!(r.count(code::INVALID_INPUT) > 0, "{:?}", blocks(&r));
    assert!(
        blocks(&r).iter().any(|b| b.contains("thread mill")),
        "{:?}",
        blocks(&r)
    );
}
