//! The tool library loader (`pathcraft.tools/1`) on untrusted text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_job::ToolLibrary;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    match ToolLibrary::from_json(text) {
        Ok(library) => {
            let again = ToolLibrary::from_json(&library.to_json());
            assert!(
                again.is_ok(),
                "a loaded library does not load again: {again:?}"
            );
        }
        Err(errs) => {
            for e in &errs {
                let _ = e.to_string();
            }
        }
    }
});
