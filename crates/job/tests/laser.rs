//! The laser in the job, machine and tool-library formats (M5.10): round trips, validation
//! pointers, the shared id space of tools and lasers, a spindle operation given a laser, and
//! files written before the laser existed reading and writing as they did (D27).

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const LINUXCNC: &str = include_str!("../../../machines/generic-linuxcnc-400x300.json");
/// The 4-axis mill of the rotary corpus (M6.18).
const LINUXCNC_4AXIS: &str = include_str!("../../../machines/generic-linuxcnc-4axis-400x300.json");

fn machines() -> BTreeMap<String, Machine> {
    let m = Machine::from_json(MACHINE).unwrap();
    BTreeMap::from([(m.id.clone(), m)])
}

fn laser() -> Value {
    json!({
        "id": "diode",
        "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20,
                   "power_min": 0.05, "power_max": 0.9 }
    })
}

fn job() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "lasers": [laser()],
        "parts": [],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op-1",
                "tool": "flat6",
                "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 },
                "heights": { "bottom": 20 }
            }]
        }]
    })
}

fn job_errors(edit: impl Fn(&mut Value)) -> Vec<DataError> {
    let mut v = job();
    edit(&mut v);
    Job::from_json(&v.to_string(), &machines())
        .err()
        .unwrap_or_default()
}

fn located(errs: &[DataError]) -> Vec<(&'static str, String)> {
    errs.iter()
        .map(|e| (e.code, e.location.to_string()))
        .collect()
}

#[test]
fn a_job_with_a_laser_round_trips() {
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    assert_eq!(j.lasers.len(), 1);
    let l = j.laser("diode").unwrap();
    assert_eq!(l.laser.spot_d, 0.2);
    assert_eq!((l.laser.power_min, l.laser.power_max), (0.05, 0.9));
    assert!(matches!(j.tool_ref("diode"), Some(ToolRef::Laser(_))));
    assert!(matches!(j.tool_ref("flat6"), Some(ToolRef::Cutter(_))));
    assert!(j.tool_ref("nothing").is_none());
    let text = j.to_json();
    let again = Job::from_json(&text, &machines()).unwrap();
    assert_eq!(again, j);
    assert_eq!(again.to_json(), text);
}

#[test]
fn a_job_without_lasers_writes_no_laser_key() {
    let mut v = job();
    v.as_object_mut().unwrap().remove("lasers");
    let j = Job::from_json(&v.to_string(), &machines()).unwrap();
    assert!(j.lasers.is_empty());
    assert!(!j.to_json().contains("laser"), "{}", j.to_json());
}

#[test]
fn a_laser_in_a_job_is_validated_at_its_field() {
    for (field, value, pointer) in [
        ("spot_d", json!(0), "/lasers/0/laser/spot_d"),
        ("spot_d", json!(-0.2), "/lasers/0/laser/spot_d"),
        ("focus_distance", json!(0), "/lasers/0/laser/focus_distance"),
        ("power_min", json!(-0.1), "/lasers/0/laser/power_min"),
        ("power_min", json!(0.95), "/lasers/0/laser/power_min"),
        ("power_max", json!(1.5), "/lasers/0/laser/power_max"),
        ("power_max", json!(0), "/lasers/0/laser/power_max"),
    ] {
        let errs = job_errors(|v| v["lasers"][0]["laser"][field] = value.clone());
        assert_eq!(
            located(&errs),
            vec![(code::INVALID_VALUE, pointer.to_owned())],
            "{field} = {value}"
        );
    }
    // A number JSON cannot hold (1e999 reads as infinite or fails to parse) never passes.
    let text = job()
        .to_string()
        .replace("\"spot_d\":0.2", "\"spot_d\":1e999");
    assert!(Job::from_json(&text, &machines()).is_err());
    // A cutter's fields are not a laser's.
    let errs = job_errors(|v| v["lasers"][0]["laser"]["flutes"] = json!(2));
    assert_eq!(errs.first().map(|e| e.code), Some(code::PARSE));
    // A bad id.
    let errs = job_errors(|v| v["lasers"][0]["id"] = json!(""));
    assert_eq!(
        located(&errs),
        vec![(code::INVALID_VALUE, "/lasers/0/id".to_owned())]
    );
}

#[test]
fn tools_and_lasers_share_their_ids() {
    let errs = job_errors(|v| v["lasers"][0]["id"] = json!("flat6"));
    assert_eq!(
        located(&errs),
        vec![(code::DUPLICATE_ID, "/lasers/0/id".to_owned())]
    );
    let errs = job_errors(|v| {
        let again = v["lasers"][0].clone();
        v["lasers"].as_array_mut().unwrap().push(again);
    });
    assert_eq!(
        located(&errs),
        vec![(code::DUPLICATE_ID, "/lasers/1/id".to_owned())]
    );
    // Renaming a tool to a laser's id is refused, and changes nothing.
    let mut j = Job::from_json(&job().to_string(), &machines()).unwrap();
    let before = j.clone();
    let e = j.rename(ItemKind::Tool, "flat6", "diode").unwrap_err();
    assert_eq!(e.code, code::DUPLICATE_ID);
    assert!(e.message.contains("laser `diode`"), "{e:?}");
    assert_eq!(j, before);
}

/// A laser is an item of the job by id (M2m.3): its id's pointer, the operations' `tool`
/// naming it, and a rename that changes both and refuses a tool's id.
#[test]
fn a_laser_is_renamed_with_the_operations_naming_it() {
    let mut j = Job::from_json(&job().to_string(), &machines()).unwrap();
    // The references and the rename do not validate: an operation naming the laser is enough.
    j.setups[0].operations[0].tool = "diode".to_owned();
    assert_eq!(
        j.id_pointer(ItemKind::Laser, "diode").as_deref(),
        Some("/lasers/0/id")
    );
    assert_eq!(j.id_pointer(ItemKind::Laser, "flat6"), None);
    assert_eq!(
        j.references(ItemKind::Laser, "diode"),
        ["/setups/0/operations/0/tool"]
    );
    assert_eq!(ItemKind::Laser.name(), "laser");
    // A tool's id is taken, and nothing changes.
    let before = j.clone();
    let e = j.rename(ItemKind::Laser, "diode", "flat6").unwrap_err();
    assert_eq!(e.code, code::DUPLICATE_ID);
    assert!(e.message.contains("tool `flat6`"), "{e:?}");
    assert_eq!(e.location.to_string(), "/lasers/0/id");
    assert_eq!(j, before);
    // The rename changes the id and the operation's tool.
    let changed = j.rename(ItemKind::Laser, "diode", "co2").unwrap();
    assert_eq!(changed, ["/lasers/0/id", "/setups/0/operations/0/tool"]);
    assert_eq!(j.lasers[0].id, "co2");
    assert_eq!(j.setups[0].operations[0].tool, "co2");
    // Serde reads the kind by its name.
    let kind: ItemKind = serde_json::from_value(json!("laser")).unwrap();
    assert_eq!(kind, ItemKind::Laser);
}

#[test]
fn a_spindle_operation_given_a_laser_is_unsupported_at_its_tool() {
    let kinds = [
        ("facing", json!({ "facing": {} })),
        ("profile", json!({ "profile": {} })),
        ("pocket", json!({ "pocket": {} })),
        ("drill", json!({ "drill": {} })),
        ("dropcutter", json!({ "dropcutter": { "stepover": 1 } })),
        ("waterline", json!({ "waterline": {} })),
        ("zlevel", json!({ "zlevel": {} })),
    ];
    for (name, kind) in kinds {
        let errs = job_errors(|v| {
            let op = &mut v["setups"][0]["operations"][0];
            op["tool"] = json!("diode");
            op["kind"] = kind.clone();
        });
        let e = errs
            .iter()
            .find(|e| e.code == code::UNSUPPORTED)
            .unwrap_or_else(|| panic!("{name}: {errs:?}"));
        assert_eq!(
            e.location.to_string(),
            "/setups/0/operations/0/tool",
            "{name}"
        );
        assert_eq!(
            e.message,
            format!(
                "operation `op-1` ({name}) is a spindle operation and `diode` is a laser; \
                 choose a cutting tool for it"
            )
        );
        // The laser exists, so it is not also an unknown reference.
        assert!(
            errs.iter().all(|e| e.code != code::UNKNOWN_REFERENCE),
            "{name}: {errs:?}"
        );
    }
    // Every kind there is works with the spindle; the check reads the head from the kind.
    let j = Job::from_json(&job().to_string(), &machines()).unwrap();
    let op = &j.setups[0].operations[0];
    assert_eq!(op.kind.head(), Head::Spindle);
    assert_eq!(j.operation_head_problem(op), None);
    // A tool that is neither is the unknown reference it always was.
    let errs = job_errors(|v| v["setups"][0]["operations"][0]["tool"] = json!("gone"));
    assert_eq!(
        located(&errs),
        vec![(
            code::UNKNOWN_REFERENCE,
            "/setups/0/operations/0/tool".to_owned()
        )]
    );
}

fn machine_with(laser: Value) -> Result<Machine, Vec<DataError>> {
    let mut v: Value = serde_json::from_str(MACHINE).unwrap();
    v["laser"] = laser;
    Machine::from_json(&v.to_string())
}

#[test]
fn a_machines_laser_round_trips_and_scales_power_to_s() {
    let m = machine_with(json!({ "s_full": 1000 })).unwrap();
    let l = m.laser.unwrap();
    assert_eq!((l.s_full, l.power_min, l.power_max), (1000.0, 0.0, 1.0));
    let text = m.to_json();
    assert!(
        text.contains("\"laser\": {\n    \"s_full\": 1000.0\n  }"),
        "{text}"
    );
    assert_eq!(Machine::from_json(&text).unwrap(), m);
    assert_eq!(Machine::from_json(&text).unwrap().to_json(), text);

    let m = machine_with(json!({ "s_full": 255, "power_min": 0.1, "power_max": 0.8 })).unwrap();
    let l = m.laser.unwrap();
    assert_eq!(l.s_value(0.0), Some(0.0));
    assert_eq!(l.s_value(0.5), Some(127.5));
    assert_eq!(l.s_value(1.0), Some(255.0));
    for p in [-0.1, 1.01, f64::NAN, f64::INFINITY] {
        assert_eq!(l.s_value(p), None, "{p}");
        assert!(!l.allows(p), "{p}");
    }
    assert!(l.allows(0.0) && l.allows(0.1) && l.allows(0.8));
    assert!(!l.allows(0.05) && !l.allows(0.9));
    assert_eq!(Machine::from_json(&m.to_json()).unwrap(), m);
}

#[test]
fn a_machines_laser_is_validated_at_its_field() {
    for (laser, pointer) in [
        (json!({ "s_full": 0 }), "/laser/s_full"),
        (json!({ "s_full": -1000 }), "/laser/s_full"),
        (
            json!({ "s_full": 1000, "power_min": -0.5 }),
            "/laser/power_min",
        ),
        (
            json!({ "s_full": 1000, "power_min": 0.9, "power_max": 0.5 }),
            "/laser/power_min",
        ),
        (
            json!({ "s_full": 1000, "power_max": 2 }),
            "/laser/power_max",
        ),
        (
            json!({ "s_full": 1000, "power_max": 0 }),
            "/laser/power_max",
        ),
    ] {
        let errs = machine_with(laser.clone()).unwrap_err();
        assert_eq!(
            located(&errs),
            vec![(code::INVALID_VALUE, pointer.to_owned())],
            "{laser}"
        );
    }
    assert_eq!(
        machine_with(json!({})).unwrap_err().first().map(|e| e.code),
        Some(code::PARSE)
    );
    assert_eq!(
        machine_with(json!({ "s_full": 1000, "watts": 5 }))
            .unwrap_err()
            .first()
            .map(|e| e.code),
        Some(code::PARSE)
    );
    // Inside a job the pointer is below the inline machine.
    let errs = job_errors(|v| {
        let mut m: Value = serde_json::from_str(MACHINE).unwrap();
        m["laser"] = json!({ "s_full": 0 });
        v["machine"] = json!({ "inline": m });
    });
    assert_eq!(
        located(&errs),
        vec![(
            code::INVALID_VALUE,
            "/machine/inline/laser/s_full".to_owned()
        )]
    );
}

/// The keys of a JSON object, sorted.
fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

/// D27: the shipped machine files, written before the laser existed, read as machines without
/// one and write back the keys they had, `laser` not among them.
#[test]
fn machine_files_from_before_the_laser_read_and_write_unchanged() {
    for text in [MACHINE, LINUXCNC] {
        assert!(!text.contains("laser"));
        let m = Machine::from_json(text).unwrap();
        assert_eq!(m.laser, None);
        let written = m.to_json();
        assert!(!written.contains("laser"), "{written}");
        assert_eq!(Machine::from_json(&written).unwrap(), m);
        let before: Value = serde_json::from_str(text).unwrap();
        let after: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(keys(&before), keys(&after));
    }
}

/// D27: every corpus job, written before the laser existed, reads without lasers and writes
/// back without a `lasers` key, its tools as they were.
#[test]
fn corpus_jobs_from_before_the_laser_read_and_write_unchanged() {
    let machines: BTreeMap<String, Machine> = [MACHINE, LINUXCNC, LINUXCNC_4AXIS]
        .iter()
        .map(|t| Machine::from_json(t).unwrap())
        .map(|m| (m.id.clone(), m))
        .collect();
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut dirs: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|d| d.unwrap().path())
        .collect();
    dirs.sort();
    let mut read = 0;
    for dir in dirs {
        let path = dir.join("job.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        // A laser job (corpus 35-laser-tag, M5.13) is not one from before the laser.
        if text.contains("\"lasers\"") {
            continue;
        }
        assert!(!text.contains("laser"), "{}", path.display());
        let j = Job::from_json(&text, &machines)
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(j.lasers.is_empty());
        let written = j.to_json();
        assert!(!written.contains("laser"), "{}", path.display());
        // Writing is a fixed point.
        let again = Job::from_json(&written, &machines).unwrap();
        assert_eq!(again, j);
        assert_eq!(again.to_json(), written);
        let after: Value = serde_json::from_str(&written).unwrap();
        assert!(after.get("lasers").is_none());
        assert_eq!(
            after["tools"].as_array().map(Vec::len),
            Some(j.tools.len()),
            "{}",
            path.display()
        );
        read += 1;
    }
    assert!(read >= 19, "only {read} corpus jobs found");
}

fn library() -> Value {
    json!({
        "schema": "pathcraft.tools/1",
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 7, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "lasers": [{
            "id": "diode",
            "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 },
            "notes": "measured on anodised aluminium"
        }]
    })
}

fn library_errors(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = library();
    edit(&mut v);
    located(
        &ToolLibrary::from_json(&v.to_string())
            .err()
            .unwrap_or_default(),
    )
}

#[test]
fn a_library_with_a_laser_round_trips_and_copies_into_a_job() {
    let lib = ToolLibrary::from_json(&library().to_string()).unwrap();
    let text = lib.to_json();
    let again = ToolLibrary::from_json(&text).unwrap();
    assert_eq!(again, lib);
    assert_eq!(again.to_json(), text);
    // Default powers and marks stay out of the file.
    assert!(!text.contains("power_") && !text.contains("demo"), "{text}");

    let l = lib.laser("diode").unwrap();
    let entry = l.entry();
    assert_eq!(entry.id, "diode");
    assert_eq!(entry.laser, l.laser);
    let mut j = Job::from_json(&job().to_string(), &machines()).unwrap();
    j.lasers = vec![entry.clone()];
    assert!(j.validate(&machines()).is_empty());
    let back = LibraryLaser::from_entry(entry);
    assert!(!back.demo && back.notes.is_empty());
    assert_eq!(back.laser, l.laser);

    // A library without lasers, and the demo library, write no `lasers` key.
    assert!(lib.laser("flat6").is_none());
    assert!(!demo_library().to_json().contains("laser"));
    assert!(!ToolLibrary::default().to_json().contains("laser"));
}

#[test]
fn a_librarys_lasers_are_validated() {
    assert_eq!(
        library_errors(|v| v["lasers"][0]["laser"]["spot_d"] = json!(0)),
        vec![(code::INVALID_VALUE, "/lasers/0/laser/spot_d".to_owned())]
    );
    assert_eq!(
        library_errors(|v| v["lasers"][0]["laser"]["power_max"] = json!(1.2)),
        vec![(code::INVALID_VALUE, "/lasers/0/laser/power_max".to_owned())]
    );
    assert_eq!(
        library_errors(|v| v["lasers"][0]["id"] = json!("flat6")),
        vec![(code::DUPLICATE_ID, "/lasers/0/id".to_owned())]
    );
    assert_eq!(
        library_errors(|v| v["lasers"][0]["id"] = json!("no spaces"))
            .first()
            .map(|e| e.0),
        Some(code::INVALID_VALUE)
    );
    // More lasers than a library holds is refused before each is checked.
    let errs = library_errors(|v| {
        let one = v["lasers"][0].clone();
        v["lasers"] = Value::Array(vec![one; MAX_LIBRARY_TOOLS + 1]);
    });
    assert_eq!(errs, vec![(code::TOO_LARGE, "/lasers".to_owned())]);
}
