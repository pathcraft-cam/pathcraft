//! The machine library (M5.27): every `machines/*.json` is a valid machine that round-trips, is
//! named for its file, and is a generic machine (no product names, golden rule 8); the library
//! holds at least eight of them, by controller, size and head. Each one runs a corpus job to a
//! verified program in `pathcraft-engine` (`machine_library_tests`).

use pathcraft_job::*;
use std::path::Path;
use std::path::PathBuf;

/// Every machine file of the repository, in file name order, with its file stem.
fn library() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../machines");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let stem = p.file_stem().unwrap().to_str().unwrap().to_owned();
            (stem, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

fn machines() -> Vec<Machine> {
    library()
        .into_iter()
        .map(|(stem, text)| {
            let m = Machine::from_json(&text).unwrap_or_else(|e| panic!("{stem}: {e:?}"));
            assert_eq!(m.id, stem, "a machine file is named by its id");
            m
        })
        .collect()
}

#[test]
fn every_machine_file_is_valid_and_round_trips() {
    for m in machines() {
        let text = m.to_json();
        let again = Machine::from_json(&text).unwrap_or_else(|e| panic!("{}: {e:?}", m.id));
        assert_eq!(again, m, "{}", m.id);
        assert_eq!(again.to_json(), text, "{}", m.id);
    }
}

/// The library holds generic machines only until the owner decides otherwise (ROADMAP.md, M5):
/// ids and names say so, and the notes say the machine is not a product.
#[test]
fn the_library_holds_at_least_eight_generic_machines() {
    let all = machines();
    assert!(all.len() >= 8, "{} machines", all.len());
    for m in &all {
        assert!(m.id.starts_with("generic-"), "{}", m.id);
        assert!(m.name.starts_with("Generic "), "{}: {}", m.id, m.name);
        assert!(m.notes.contains("not a product"), "{}: {}", m.id, m.notes);
        // Every machine places its WCS origin, so the oracle checks the envelope in machine
        // coordinates (architecture §5).
        assert!(m.wcs_hint.contains_key(&WcsRegister::G54), "{}", m.id);
    }
    // Both v1 dialects built so far, routers and mills, spindles and lasers.
    for dialect in ["grbl-1.1", "linuxcnc"] {
        let n = all
            .iter()
            .filter(|m| m.controller.dialect == dialect)
            .count();
        assert!(n >= 3, "{dialect}: {n} machines");
    }
    assert!(all.iter().filter(|m| m.laser.is_some()).count() >= 2);
    for control in [SpindleControl::Pwm, SpindleControl::OnOff] {
        assert!(
            all.iter().any(|m| m.spindle.control == control),
            "{control:?}"
        );
    }
}

/// GRBL scales the S word by one setting, `$30`, for the spindle and the laser alike: on a GRBL
/// machine with a speed-controlled spindle, the laser's full power is the spindle's top speed.
#[test]
fn a_grbl_machines_laser_shares_the_spindles_s_scale() {
    let lasers: Vec<_> = machines()
        .into_iter()
        .filter(|m| m.laser.is_some())
        .collect();
    assert!(!lasers.is_empty());
    for m in lasers {
        let l = m.laser.unwrap();
        assert!(l.s_full > 0.0 && l.power_min <= l.power_max, "{}", m.id);
        if m.controller.dialect == "grbl-1.1" {
            assert_eq!(m.spindle.control, SpindleControl::Pwm, "{}", m.id);
            assert_eq!(l.s_full, m.spindle.max_rpm, "{}", m.id);
        }
    }
}

/// Stock GRBL 1.1 rejects M6, and the posts write no M6 yet: every machine changes tools by
/// hand, one file per tool (architecture §5).
#[test]
fn every_machine_changes_tools_by_hand_in_split_files() {
    for m in machines() {
        assert_eq!(
            m.tool_change,
            ToolChange {
                kind: ToolChangeKind::Manual,
                procedure: ToolChangeProcedure::SplitFiles
            },
            "{}",
            m.id
        );
    }
}
