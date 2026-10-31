//! Imports the STEP files named in `PATHCRAFT_STEP_FILES` (one path per line) and prints, per
//! file, the result and the time it took: the measurement behind the corpus numbers of
//! architecture §3 (the corpus test itself is M3.12's). Run with
//! `cargo test --release -p pathcraft-import --features step --test step_files -- --ignored --nocapture`.
#![cfg(feature = "step")]

use pathcraft_import::step::Limits;
use pathcraft_import::step::StepError;
use pathcraft_import::step::read;
use pathcraft_mesh::stl::Units;
use std::time::Instant;

#[test]
#[ignore = "reads files outside the repository (PATHCRAFT_STEP_FILES)"]
// The time is measured, never output (architecture §10).
#[allow(clippy::disallowed_methods)]
fn import_the_named_files() {
    let list = std::env::var("PATHCRAFT_STEP_FILES").unwrap_or_default();
    for path in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut line = String::new();
        for units in [Units::Millimetres, Units::Inches] {
            let start = Instant::now();
            let r = read(&bytes, units, Limits::default());
            let secs = start.elapsed().as_secs_f64();
            match r {
                Err(StepError::UnitsMismatch { .. }) => continue,
                Ok((mesh, report)) => {
                    line = format!(
                        "{name}\tOK\t{secs:.2} s\t{} faces, {} triangles, {} vertices, {} steps of work",
                        report.faces,
                        mesh.triangle_count(),
                        mesh.vertices().len(),
                        report.work
                    );
                }
                Err(e) => line = format!("{name}\tERR\t{secs:.2} s\t{e}"),
            }
            break;
        }
        println!("{line}");
    }
}
