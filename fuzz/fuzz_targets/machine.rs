//! The machine file loader (`pathcraft.machine/1`) on untrusted text, and the kinematic chain
//! of a machine that loads.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_job::Machine;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    match Machine::from_json(text) {
        Ok(machine) => {
            let _ = machine.chain(None);
            let _ = machine.chain(Some([0.0, 0.0, 0.0]));
            let again = Machine::from_json(&machine.to_json());
            assert!(
                again.is_ok(),
                "a loaded machine does not load again: {again:?}"
            );
        }
        Err(errs) => {
            for e in &errs {
                let _ = e.to_string();
            }
        }
    }
});
