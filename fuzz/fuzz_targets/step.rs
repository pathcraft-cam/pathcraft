//! STEP import on untrusted bytes, as the engine's part loader calls it: in mm and, when the
//! file states other units, once more in those. Every panic is a crash: the import, its
//! ISO 10303-21 reader included, is PathCraft's own code (architecture §3).
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_import::step;
use pathcraft_mesh::stl::Units;

fuzz_target!(|data: &[u8]| {
    let read = |u| step::read(data, u, step::Limits::default());
    let r = match read(Units::Millimetres) {
        Err(step::StepError::UnitsMismatch { file, .. }) => read(file),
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
