//! The job file loader (`pathcraft.job/1`) on untrusted text, with the machine library its
//! `{"ref": …}` machines resolve against, as the engine's `job.load` calls it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use std::collections::BTreeMap;
use std::sync::OnceLock;

const MACHINES: &[&str] = &[
    include_str!("../../machines/generic-grbl-300x300.json"),
    include_str!("../../machines/generic-linuxcnc-400x300.json"),
];

fn machines() -> &'static BTreeMap<String, Machine> {
    static M: OnceLock<BTreeMap<String, Machine>> = OnceLock::new();
    M.get_or_init(|| {
        MACHINES
            .iter()
            .filter_map(|t| Machine::from_json(t).ok())
            .map(|m| (m.id.clone(), m))
            .collect()
    })
}

fuzz_target!(|data: &[u8]| {
    // The engine refuses a job file that is not UTF-8 before it parses it.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    match Job::from_json(text, machines()) {
        Ok(job) => {
            // A job that loads is written back and loads again.
            let again = Job::from_json(&job.to_json(), machines());
            assert!(again.is_ok(), "a loaded job does not load again: {again:?}");
        }
        Err(errs) => {
            for e in &errs {
                let _ = e.to_string();
            }
        }
    }
});
