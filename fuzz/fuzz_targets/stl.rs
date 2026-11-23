//! STL import (binary and ASCII) on untrusted bytes, as the engine's part loader calls it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_mesh::stl;

fuzz_target!(|data: &[u8]| {
    match stl::read(data, stl::Units::Millimetres, stl::Limits::default()) {
        Ok((mesh, report)) => {
            let _ = report.to_string();
            let _ = mesh.bbox();
        }
        Err(e) => {
            let _ = e.to_string();
        }
    }
});
