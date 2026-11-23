//! The G-code reader on untrusted bytes: every profile, strict and lenient, on a 3-axis and a
//! rotary machine, with the default caps the oracle and the simulation read with.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_gcode::Joints;
use pathcraft_gcode::Limits;
use pathcraft_gcode::Machine;
use pathcraft_gcode::Profile;
use pathcraft_gcode::lex;
use pathcraft_gcode::read;
use pathcraft_geom::Vec3;

fuzz_target!(|data: &[u8]| {
    let limits = Limits::default();
    let three = Machine::three_axis(Vec3::new(0.0, 0.0, 50.0));
    let rotary = Machine {
        start: Joints {
            xyz: Vec3::new(0.0, 0.0, 50.0),
            a: Some(0.0),
            b: Some(0.0),
            c: Some(0.0),
        },
        wcs_origin: Some(Vec3::new(-100.0, -100.0, -10.0)),
    };
    for profile in [Profile::rs274ngc(), Profile::grbl_1_1()] {
        show(read(data, &profile, &three, &limits));
        show(read(data, &profile.clone().lenient(), &three, &limits));
        show(read(data, &profile, &rotary, &limits));
        if let Err(d) = lex(data, &profile, &limits) {
            let _ = d.to_string();
        }
    }
});

/// Formats what a caller prints: the warnings and the error.
fn show(r: Result<pathcraft_gcode::Program, pathcraft_gcode::Diagnostic>) {
    match r {
        Ok(p) => {
            for w in &p.warnings {
                let _ = w.to_string();
            }
        }
        Err(d) => {
            let _ = d.to_string();
        }
    }
}
