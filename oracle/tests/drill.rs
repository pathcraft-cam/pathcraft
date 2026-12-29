//! Drills (D151): the oracle refuses a drill tool as unsupported until it sweeps the drill's
//! cone tip and refuses moves in material across the tool axis (roadmap M2l.22).

mod common;
use common::*;
use pathcraft_oracle::code;
use pathcraft_oracle::profile::ToolModel;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn drill_tool(number: u32) -> Tool {
    let cutter = Cutter::Drill {
        d: 5.0,
        point_angle: 118.0,
    };
    Tool {
        number,
        name: format!("{} T{number}", cutter.kind_name()),
        cutter,
        measured_d: None,
        flute_length: 30.0,
        shank_d: 5.0,
        stickout: 40.0,
        gauge_length: 60.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

#[test]
fn a_drill_is_refused_until_the_oracle_reads_it() {
    let e = ToolModel::from_tool(&drill_tool(1)).unwrap_err();
    assert!(e.contains("drill"), "{e}");
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0)),
        v(0.0, 0.0, -5.0),
        v(20.0, 20.0, 0.0),
    );
    inp.tools.insert(1, drill_tool(1));
    let r = verify(&text(&program(&[])), &inp);
    assert!(!r.pass);
    assert!(r.count(code::INVALID_INPUT) > 0, "{:?}", blocks(&r));
}
