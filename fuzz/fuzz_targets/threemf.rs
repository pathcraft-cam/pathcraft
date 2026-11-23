//! 3MF import (the ZIP container, its Deflate entries and the model XML) on untrusted bytes, as
//! the engine's part loader calls it: in mm and, when the model states other units, once more
//! in those.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_import::threemf;
use pathcraft_mesh::stl::Units;

fuzz_target!(|data: &[u8]| {
    let read = |u| threemf::read(data, u, threemf::Limits::default());
    let r = match read(Units::Millimetres) {
        Err(threemf::ThreeMfError::UnitsMismatch { file, .. }) => read(file.family()),
        r => r,
    };
    match r {
        Ok((mesh, report)) => {
            let _ = report.to_string();
            let _ = mesh.bbox();
        }
        Err(e) => {
            let _ = e.to_string();
        }
    }
});
