//! The tool library format, `pathcraft.tools/1` (D58): round trips, every malformed file an
//! error with its location (never a panic), the demo library, and a library tool copied into a
//! job that then validates.

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

const GRBL: &str = include_str!("../../../machines/generic-grbl-300x300.json");
const LINUXCNC: &str = include_str!("../../../machines/generic-linuxcnc-400x300.json");

fn machines() -> BTreeMap<String, Machine> {
    [GRBL, LINUXCNC]
        .iter()
        .map(|t| Machine::from_json(t).unwrap())
        .map(|m| (m.id.clone(), m))
        .collect()
}

fn library_json() -> Value {
    json!({
        "schema": "pathcraft.tools/1",
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 7, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            },
            "presets": [{ "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
                          "step_down": 1.5, "step_over": 2.4 }],
            "notes": "my own"
        }]
    })
}

/// (code, pointer or line) of every problem.
fn problems(text: &str) -> Vec<(&'static str, String)> {
    match ToolLibrary::from_json(text) {
        Ok(_) => Vec::new(),
        Err(errs) => errs
            .iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

fn edited(edit: impl Fn(&mut Value)) -> Vec<(&'static str, String)> {
    let mut v = library_json();
    edit(&mut v);
    problems(&v.to_string())
}

#[test]
fn library_round_trips_byte_for_byte() {
    let lib = ToolLibrary::from_json(&library_json().to_string()).unwrap();
    let text = lib.to_json();
    let again = ToolLibrary::from_json(&text).unwrap();
    assert_eq!(again, lib);
    assert_eq!(again.to_json(), text);
    assert!(text.ends_with("}\n"));
    // Defaults stay out of the file: no demo marks, no empty lists.
    assert!(!text.contains("demo"), "{text}");
    let demo = demo_library();
    assert_eq!(ToolLibrary::from_json(&demo.to_json()).unwrap(), demo);
}

#[test]
fn malformed_libraries_are_errors_with_locations() {
    // Not JSON, another format, no schema, a JSON value that is no library.
    assert_eq!(problems("{ not json")[0].0, code::PARSE);
    assert_eq!(problems("")[0].0, code::PARSE);
    assert_eq!(
        problems(r#"{"schema": "pathcraft.job/1", "tools": []}"#),
        vec![(code::SCHEMA_VERSION, "/schema".to_owned())]
    );
    assert_eq!(
        problems(r#"{"tools": []}"#),
        vec![(code::SCHEMA_VERSION, "/schema".to_owned())]
    );
    assert_eq!(problems("[1, 2]")[0].0, code::PARSE);
    assert_eq!(
        problems(r#"{"schema": "pathcraft.tools/1", "tools": 3}"#)[0].0,
        code::PARSE
    );
    // An unknown field.
    assert_eq!(edited(|v| v["colour"] = json!("red"))[0].0, code::PARSE);
    // Values: a bad id, a repeated id, a broken tool, a preset that is not positive.
    assert_eq!(
        edited(|v| v["tools"][0]["id"] = json!("a b")),
        vec![(code::INVALID_VALUE, "/tools/0/id".to_owned())]
    );
    assert_eq!(
        edited(|v| {
            let t = v["tools"][0].clone();
            v["tools"].as_array_mut().unwrap().push(t);
        }),
        vec![(code::DUPLICATE_ID, "/tools/1/id".to_owned())]
    );
    assert_eq!(
        edited(|v| v["tools"][0]["tool"]["cutter"]["d"] = json!(-6)),
        vec![(code::INVALID_VALUE, "/tools/0/tool/cutter/d".to_owned())]
    );
    assert_eq!(
        edited(|v| v["tools"][0]["tool"]["number"] = json!(0)),
        vec![(code::INVALID_VALUE, "/tools/0/tool/number".to_owned())]
    );
    assert_eq!(
        edited(|v| v["tools"][0]["presets"][0]["rpm"] = json!(0)),
        vec![(code::INVALID_VALUE, "/tools/0/presets/0/rpm".to_owned())]
    );
    // T numbers may repeat in a library: the job assigns them.
    assert!(
        edited(|v| {
            let mut t = v["tools"][0].clone();
            t["id"] = json!("other");
            v["tools"].as_array_mut().unwrap().push(t);
        })
        .is_empty()
    );
}

/// A library tool's T number is optional (M2d.7, an additive change of `pathcraft.tools/1`):
/// a library without numbers, or with one number on several tools, reads, writes no number
/// it was not given, and round trips; a number given is still checked.
#[test]
fn t_numbers_are_optional_and_may_repeat_in_a_library() {
    let mut v = library_json();
    v["tools"][0]["tool"]
        .as_object_mut()
        .unwrap()
        .remove("number");
    let mut second = v["tools"][0].clone();
    second["id"] = json!("flat6b");
    second["tool"]["number"] = json!(3);
    let mut third = second.clone();
    third["id"] = json!("flat6c");
    v["tools"].as_array_mut().unwrap().extend([second, third]);
    let lib = ToolLibrary::from_json(&v.to_string()).unwrap();
    let numbers: Vec<Option<u32>> = lib.tools.iter().map(|t| t.tool.number).collect();
    assert_eq!(numbers, [None, Some(3), Some(3)]);
    let text = lib.to_json();
    assert_eq!(text.matches("\"number\"").count(), 2, "{text}");
    assert_eq!(ToolLibrary::from_json(&text).unwrap(), lib);
    // Its copy into a job gets a number there.
    assert_eq!(lib.tools[0].entry(4).tool.number, 4);
    assert_eq!(
        edited(|v| v["tools"][0]["tool"]["number"] = json!(null)),
        Vec::<(&str, String)>::new()
    );
    assert_eq!(
        edited(|v| v["tools"][0]["tool"]["number"] = json!(-1))[0].0,
        code::PARSE
    );
}

/// A library tool copied into a job keeps its T number where no job tool has it, and gets the
/// next one after the job's highest otherwise, as does a tool without one.
#[test]
fn a_copy_into_a_job_keeps_a_free_number_or_gets_the_next() {
    let used = std::collections::BTreeSet::from([1, 2, 5]);
    assert_eq!(job_number(Some(3), &used), 3);
    assert_eq!(job_number(Some(2), &used), 6);
    assert_eq!(job_number(None, &used), 6);
    assert_eq!(job_number(Some(0), &used), 6);
    assert_eq!(job_number(None, &Default::default()), 1);
    assert_eq!(job_number(Some(9), &Default::default()), 9);
    // At the top of the range, the lowest free number.
    let top = std::collections::BTreeSet::from([1, u32::MAX]);
    assert_eq!(job_number(None, &top), 2);
}

#[test]
fn oversized_libraries_are_refused_before_parsing() {
    let big = format!(
        r#"{{"schema": "pathcraft.tools/1", "tools": [], "pad": "{}"}}"#,
        "x".repeat(MAX_LIBRARY_BYTES)
    );
    assert_eq!(problems(&big), vec![(code::TOO_LARGE, "/".to_owned())]);
    // Too many tools, too many presets.
    let mut v = library_json();
    let t = v["tools"][0].clone();
    v["tools"] = Value::Array(
        (0..=MAX_LIBRARY_TOOLS)
            .map(|i| {
                let mut t = t.clone();
                t["id"] = json!(format!("t{i}"));
                t["presets"] = json!([]);
                t["notes"] = json!("");
                t
            })
            .collect(),
    );
    assert_eq!(
        problems(&v.to_string()),
        vec![(code::TOO_LARGE, "/tools".to_owned())]
    );
    assert_eq!(
        edited(|v| {
            let p = v["tools"][0]["presets"][0].clone();
            v["tools"][0]["presets"] = Value::Array(vec![p; MAX_PRESETS + 1]);
        }),
        vec![(code::TOO_LARGE, "/tools/0/presets".to_owned())]
    );
}

#[test]
fn demo_library_is_valid_and_marked_demo() {
    let demo = demo_library();
    assert!(demo.validate().is_empty(), "{:?}", demo.validate());
    assert!(demo.tools.len() >= 4);
    for t in &demo.tools {
        assert!(t.demo, "{}", t.id);
        assert!(t.tool.name.contains("(demo)"), "{}", t.tool.name);
        assert!(t.notes.contains("Demo"), "{}", t.id);
        assert!(t.presets.iter().all(|p| p.demo), "{}", t.id);
    }
    let kinds: Vec<&str> = demo
        .tools
        .iter()
        .map(|t| t.tool.cutter.kind_name())
        .collect();
    for k in [
        "flat end mill",
        "ball end mill",
        "bull-nose end mill",
        "V-bit",
        "chamfer mill",
        "engraver",
    ] {
        assert!(kinds.contains(&k), "{k}");
    }
    // The cone kinds carry no presets and say what they are for: the V-bit and the engraver
    // engrave, the chamfer mill chamfers.
    for t in demo
        .tools
        .iter()
        .filter(|t| t.tool.cutter.corner_radius().is_none())
    {
        assert!(t.presets.is_empty(), "{}", t.id);
        let says = if t.id == "chamfer90" {
            "for the `chamfer` operation"
        } else {
            "for engraving"
        };
        assert!(t.notes.contains(says), "{}: {}", t.id, t.notes);
        let engrave: OpKind = serde_json::from_value(serde_json::json!({ "engrave": {} })).unwrap();
        assert_eq!(
            engrave.takes_cutter(&t.tool.cutter),
            t.id != "chamfer90",
            "{}",
            t.id
        );
        let chamfer: OpKind =
            serde_json::from_value(serde_json::json!({ "chamfer": { "width": 1.0 } })).unwrap();
        assert_eq!(
            chamfer.takes_cutter(&t.tool.cutter),
            t.id != "engraver30",
            "{}",
            t.id
        );
    }
}

/// Each demo tool copied into a job (as the UI does: its entry, a free id and T number) leaves
/// a job that validates against both generic machines, with a new operation on aluminium and
/// on acrylic stock taking the preset's numbers: they lie within every generic machine's
/// limits.
#[test]
fn library_tools_copied_into_a_job_validate() {
    let machines = machines();
    for machine in machines.keys() {
        for material in [
            json!("aluminium"),
            json!({ "plastic": { "kind": "acrylic" } }),
        ] {
            let mut job = json!({
                "schema": "pathcraft.job/1",
                "machine": { "ref": { "id": machine } },
                "tools": [],
                "parts": [],
                "setups": [{
                    "id": "top",
                    "stock": {
                        "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 20] } },
                        "material": material
                    },
                    "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
                    "operations": []
                }]
            });
            for t in demo_library().tools {
                let used = job["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t["tool"]["number"].as_u64().unwrap() as u32)
                    .collect();
                let entry =
                    serde_json::to_value(t.entry(job_number(t.tool.number, &used))).unwrap();
                job["tools"].as_array_mut().unwrap().push(entry);
                // Facing takes flat end mills only; the ball and bull-nose are only added.
                if !matches!(t.tool.cutter, pathcraft_tool::Cutter::Flat { .. }) {
                    continue;
                }
                let Some(p) = t
                    .presets
                    .iter()
                    .find(|p| serde_json::to_value(&p.material).unwrap() == material)
                else {
                    continue;
                };
                let op = json!({
                    "id": format!("face-{}", t.id.replace('.', "-")),
                    "tool": t.id,
                    "kind": { "facing": { "stepover": p.step_over / t.tool.cutter.diameter() } },
                    "feeds": { "rpm": p.rpm, "cut": p.cut, "plunge": p.plunge },
                    "heights": { "bottom": 19, "step_down": p.step_down }
                });
                job["setups"][0]["operations"]
                    .as_array_mut()
                    .unwrap()
                    .push(op);
            }
            let parsed = Job::from_json(&job.to_string(), &machines);
            assert!(parsed.is_ok(), "{machine}, {material}: {parsed:?}");
            // The presets keep their demo marks in the job.
            let job = parsed.unwrap();
            assert!(job.tools.iter().flat_map(|t| &t.presets).all(|p| p.demo));
        }
    }
}

#[test]
fn a_job_tool_saved_back_is_the_users() {
    let mut demo = demo_library().tools.remove(1);
    let mut entry = demo.entry(5);
    entry.presets[0].rpm = 11000.0;
    entry.presets[0].demo = false;
    let saved = LibraryTool::from_entry(entry.clone());
    assert!(!saved.demo);
    assert!(saved.notes.is_empty());
    assert_eq!(saved.entry(5), entry);
    assert_eq!(saved.tool.number, Some(5));
    // The preset not touched keeps its mark.
    assert!(saved.presets[1].demo);
    demo.presets.clear();
    assert!(demo.entry(1).presets.is_empty());
}

/// Checks a seed of the fuzz corpus (`fuzz/seeds/tools`, docs/workflow.md, "Fuzzing") against
/// the bytes generated here; `PATHCRAFT_BLESS=1` rewrites it.
fn fuzz_seed(name: &str, bytes: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/seeds/tools")
        .join(name);
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == bytes),
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
        path.display()
    );
}

/// The seeds are the demo library and the small library of these tests.
#[test]
fn the_fuzz_seeds_are_current() {
    fuzz_seed("demo-library.json", demo_library().to_json().as_bytes());
    let small = ToolLibrary::from_json(&library_json().to_string()).unwrap();
    fuzz_seed("small-library.json", small.to_json().as_bytes());
}
