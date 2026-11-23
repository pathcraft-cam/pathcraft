//! DXF import on untrusted bytes, as the engine's part loader calls it: in mm and, when the
//! file states other units, once more in those.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_import::dxf;
use pathcraft_mesh::stl::Units;

fuzz_target!(|data: &[u8]| {
    let read = |u| dxf::read(data, u, dxf::Limits::default());
    let r = match read(Units::Millimetres) {
        Err(dxf::DxfError::UnitsMismatch { file, .. }) => read(file),
        r => r,
    };
    match r {
        Ok((drawing, report)) => {
            let _ = report.to_string();
            let _ = drawing.bbox();
        }
        Err(e) => {
            let _ = e.to_string();
        }
    }
});
