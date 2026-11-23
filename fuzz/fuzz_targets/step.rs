//! STEP import on untrusted bytes, as the engine's part loader calls it: in mm and, when the
//! file states other units, once more in those.
//!
//! The import catches a panic of its ISO 10303-21 parser (`ruststep`) and returns it as an error
//! (architecture §3). libFuzzer's panic hook would abort on that panic before it is caught, so
//! this target's hook lets a panic raised inside the parser's crates unwind and aborts on every
//! other one. A panic that escapes the import still ends the run: the harness aborts on it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_import::step;
use pathcraft_mesh::stl::Units;

/// The crates of the parser, as they appear in a panic's source path.
const PARSER_CRATES: &[&str] = &["/ruststep-", "/nom-"];

fuzz_target!(
    init: {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let in_parser = info
                .location()
                .is_some_and(|l| PARSER_CRATES.iter().any(|c| l.file().contains(c)));
            if !in_parser {
                // libfuzzer-sys's hook: print the panic, then abort.
                default(info);
            }
        }));
    },
    |data: &[u8]| {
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
    }
);
