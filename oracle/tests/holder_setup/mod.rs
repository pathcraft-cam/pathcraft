//! The setup shared by the rotary holder tests (`holder.rs`) and the cost example
//! (`examples/holder_cost.rs`): the fourth axis, the bar about it, a tool with one holder
//! section and the program frame that indexes to A = 90.
#![allow(dead_code)]

use crate::common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_tool::HolderSection;
use pathcraft_tool::Tool;

/// `height_noise_mm`: stock this far inside a piece is not contact.
pub const NOISE: f64 = 0.0005;

pub fn fourth_axis() -> Chain {
    let lin = |name: &str, d: pathcraft_geom::Vec3| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: v(0.0, 0.0, 0.0),
            range: Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0)),
            lin("Y", v(0.0, 1.0, 0.0)),
            lin("Z", v(0.0, 0.0, 1.0)),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

/// The bar about the axis with the part `[0, 40] × [−h, h]²` inside it and `tool` as T1.
pub fn bar(h: f64, tool: Tool) -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -h, -h), v(40.0, h, h)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: None,
        max: None,
        max_feed: 3600.0,
    });
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 20.0,
        unit_body_in_fixtures: true,
    };
    inp.resolution.cell = 0.25;
    inp.start = v(0.0, 0.0, 30.0);
    inp.tools.insert(1, tool);
    inp
}

/// A 6 mm flat cutter with `flute` mm of flutes, a `shank_d` shank to `stickout`, and one
/// holder section above it from `z0` to `z0 + 12` of diameters `d0` to `d1`.
pub fn holder_tool(flute: f64, shank_d: f64, stickout: f64, z0: f64, d0: f64, d1: f64) -> Tool {
    let mut t = flat_tool(1, 6.0);
    t.flute_length = flute;
    t.shank_d = shank_d;
    t.stickout = stickout;
    t.gauge_length = z0 + 40.0;
    t.holder = vec![HolderSection {
        z0,
        z1: z0 + 12.0,
        d0,
        d1,
    }];
    t
}

pub fn program(body: &[&str]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft holder test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A90",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    l.extend(body.iter().map(|s| s.to_string()));
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

pub fn holder(r: &Report) -> Vec<&pathcraft_oracle::Finding> {
    r.with_code(code::HOLDER_CONTACT).collect()
}
