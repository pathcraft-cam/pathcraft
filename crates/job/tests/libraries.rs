//! M2i.3: the fields of several tool libraries (D119, additive, D27): a library file's optional
//! `name`, a library tool's optional `group`, a job tool's optional `library` (and `library_id`,
//! the linked library tool's id where it differs) and a job's optional `libraries`. Old files read
//! and write as before; the new fields round-trip; a bad name is refused at its pointer; a tool's
//! `library` need not be among the job's `libraries` (the library may be missing on this
//! computer).

use pathcraft_job::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

/// Every machine PathCraft ships, by id (the corpus jobs name several).
fn machines() -> BTreeMap<String, Machine> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../machines");
    std::fs::read_dir(&dir)
        .unwrap()
        .map(|d| d.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| Machine::from_json(&std::fs::read_to_string(&p).unwrap()).unwrap())
        .map(|m| (m.id.clone(), m))
        .collect()
}

fn tool(id: &str, number: u32) -> Value {
    json!({
        "id": id,
        "tool": {
            "number": number, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        }
    })
}

fn job() -> Value {
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "plate" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [tool("flat6", 1), tool("flat6b", 2)],
        "parts": [],
        "setups": [{
            "id": "top",
            "stock": {
                "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 10] } },
                "material": "aluminium"
            },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "face", "tool": "flat6", "kind": { "facing": {} },
                "heights": { "bottom": 9 },
                "feeds": { "rpm": 12000, "cut": 1800, "plunge": 500 }
            }]
        }]
    })
}

fn library() -> Value {
    json!({ "schema": "pathcraft.tools/1", "tools": [tool("flat6", 1)] })
}

/// The codes and pointers of a job's problems.
fn job_errors(v: &Value) -> Vec<(&'static str, String)> {
    match Job::from_json(&v.to_string(), &machines()) {
        Ok(_) => Vec::new(),
        Err(errs) => errs
            .iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

/// The codes and pointers of a library's problems.
fn library_errors(v: &Value) -> Vec<(&'static str, String)> {
    match ToolLibrary::from_json(&v.to_string()) {
        Ok(_) => Vec::new(),
        Err(errs) => errs
            .iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect(),
    }
}

/// D27: every corpus job, written before several libraries existed, reads without them and
/// writes back without the new keys; writing is a fixed point.
#[test]
fn corpus_jobs_read_and_write_without_the_new_fields() {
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
        let j = Job::from_json(&text, &machines())
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(j.libraries.is_empty(), "{}", path.display());
        assert!(j.tools.iter().all(|t| t.library.is_none()));
        let written = j.to_json();
        let out: Value = serde_json::from_str(&written).unwrap();
        assert!(out.get("libraries").is_none(), "{}", path.display());
        for t in out["tools"].as_array().unwrap() {
            assert!(t.get("library").is_none(), "{}", path.display());
        }
        let again = Job::from_json(&written, &machines()).unwrap();
        assert_eq!(again, j);
        assert_eq!(again.to_json(), written);
        read += 1;
    }
    assert!(read >= 19, "only {read} corpus jobs found");
}

/// D27: a library file without the new fields (the demo library PathCraft ships, and a
/// minimal one) reads without them and writes back without them.
#[test]
fn old_library_files_read_and_write_without_the_new_fields() {
    let demo = demo_library().to_json();
    for text in [demo, library().to_string()] {
        let l = ToolLibrary::from_json(&text).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(l.name, None);
        assert!(l.tools.iter().all(|t| t.group.is_none()));
        let written = l.to_json();
        let out: Value = serde_json::from_str(&written).unwrap();
        assert!(out.get("name").is_none());
        for t in out["tools"].as_array().unwrap() {
            assert!(t.get("group").is_none());
        }
        assert_eq!(ToolLibrary::from_json(&written).unwrap(), l);
    }
}

#[test]
fn the_new_fields_round_trip_in_a_job() {
    let mut v = job();
    v["libraries"] = json!(["Shop", "Engraving bits"]);
    v["tools"][0]["library"] = json!("Shop");
    let j = Job::from_json(&v.to_string(), &machines()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        j.libraries,
        vec!["Shop".to_owned(), "Engraving bits".to_owned()]
    );
    assert_eq!(j.tools[0].library.as_deref(), Some("Shop"));
    assert_eq!(j.tools[1].library, None);
    let out: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(out["libraries"], v["libraries"]);
    assert_eq!(out["tools"][0]["library"], json!("Shop"));
    assert!(out["tools"][1].get("library").is_none());
}

#[test]
fn the_new_fields_round_trip_in_a_library() {
    let mut v = library();
    v["name"] = json!("Shop");
    v["tools"][0]["group"] = json!("roughing");
    let l = ToolLibrary::from_json(&v.to_string()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(l.name.as_deref(), Some("Shop"));
    assert_eq!(l.tools[0].group.as_deref(), Some("roughing"));
    let out: Value = serde_json::from_str(&l.to_json()).unwrap();
    assert_eq!(out["name"], json!("Shop"));
    assert_eq!(out["tools"][0]["group"], json!("roughing"));
    // The copy into a job names no library and leaves the group in the library; the copy back
    // has neither.
    let entry = l.tools[0].entry(1);
    assert_eq!(entry.library, None);
    assert_eq!(LibraryTool::from_entry(entry).group, None);
}

/// D119: the library a tool came from may be missing on this computer, so a `library` that
/// the job's `libraries` do not list is no error; an empty list likewise.
#[test]
fn a_tools_library_need_not_be_listed_by_the_job() {
    let mut v = job();
    v["tools"][0]["library"] = json!("Elsewhere");
    assert_eq!(job_errors(&v), vec![]);
    v["libraries"] = json!(["Shop"]);
    assert_eq!(job_errors(&v), vec![]);
}

/// The bad names of every new field, each refused at its pointer.
fn bad_names() -> Vec<(Value, &'static str)> {
    vec![
        (json!(""), "an empty"),
        (json!("   "), "an empty"),
        (json!(" Shop"), "start or end with a space"),
        (json!("Shop "), "start or end with a space"),
        (json!("x".repeat(MAX_NAME_CHARS + 1)), "characters"),
        (json!("two\nlines"), "control character"),
    ]
}

#[test]
fn a_bad_library_name_in_a_job_is_refused() {
    for (bad, says) in bad_names() {
        let mut v = job();
        v["libraries"] = json!(["Shop", bad.clone()]);
        assert_eq!(
            job_errors(&v),
            vec![(code::INVALID_VALUE, "/libraries/1".to_owned())],
            "{bad}"
        );
        let errs = Job::from_json(&v.to_string(), &machines()).unwrap_err();
        assert!(errs[0].message.contains(says), "{}", errs[0].message);

        let mut v = job();
        v["tools"][1]["library"] = bad.clone();
        assert_eq!(
            job_errors(&v),
            vec![(code::INVALID_VALUE, "/tools/1/library".to_owned())],
            "{bad}"
        );
    }
    // The longest name is fine, counted in characters, not bytes.
    let mut v = job();
    v["libraries"] = json!(["ü".repeat(MAX_NAME_CHARS)]);
    v["tools"][0]["library"] = json!("ü".repeat(MAX_NAME_CHARS));
    assert_eq!(job_errors(&v), vec![]);
}

#[test]
fn a_job_lists_a_library_once_and_at_most_the_cap() {
    let mut v = job();
    v["libraries"] = json!(["Shop", "Lab", "Shop"]);
    assert_eq!(
        job_errors(&v),
        vec![(code::DUPLICATE_ID, "/libraries/2".to_owned())]
    );
    let names: Vec<String> = (0..=MAX_JOB_LIBRARIES)
        .map(|i| format!("lib {i}"))
        .collect();
    v["libraries"] = json!(names);
    assert_eq!(
        job_errors(&v),
        vec![(code::TOO_LARGE, "/libraries".to_owned())]
    );
    v["libraries"] = json!(names[..MAX_JOB_LIBRARIES]);
    assert_eq!(job_errors(&v), vec![]);
}

#[test]
fn a_bad_library_name_or_group_is_refused() {
    for (bad, _) in bad_names() {
        let mut v = library();
        v["name"] = bad.clone();
        assert_eq!(
            library_errors(&v),
            vec![(code::INVALID_VALUE, "/name".to_owned())],
            "{bad}"
        );
        let mut v = library();
        v["tools"][0]["group"] = bad.clone();
        assert_eq!(
            library_errors(&v),
            vec![(code::INVALID_VALUE, "/tools/0/group".to_owned())],
            "{bad}"
        );
    }
}

#[test]
fn the_new_fields_have_their_types() {
    // A name that is not a string, and a list that is not one, are parse errors.
    let mut v = job();
    v["libraries"] = json!("Shop");
    assert!(Job::from_json(&v.to_string(), &machines()).is_err());
    let mut v = job();
    v["tools"][0]["library"] = json!(3);
    assert!(Job::from_json(&v.to_string(), &machines()).is_err());
    let mut v = library();
    v["tools"][0]["group"] = json!(["a"]);
    assert!(ToolLibrary::from_json(&v.to_string()).is_err());
}

/// A job tool renamed on its way into the job (`flat6` became `flat6-2`) keeps the id of the
/// library tool it is linked to in `library_id`; absent, the id is the same.
#[test]
fn a_library_id_round_trips_and_needs_a_library() {
    let mut v = job();
    v["libraries"] = json!(["Shop"]);
    v["tools"][1]["library"] = json!("Shop");
    v["tools"][1]["library_id"] = json!("flat6");
    let j = Job::from_json(&v.to_string(), &machines()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(j.tools[1].library_id.as_deref(), Some("flat6"));
    assert_eq!(j.tools[0].library_id, None);
    let out: Value = serde_json::from_str(&j.to_json()).unwrap();
    assert_eq!(out["tools"][1]["library_id"], json!("flat6"));
    assert!(out["tools"][0].get("library_id").is_none());
    // Old files and a copy from the library have none.
    assert_eq!(demo_library().tools[0].entry(1).library_id, None);

    // Without the library it is in: refused at the id.
    let mut v = job();
    v["tools"][1]["library_id"] = json!("flat6");
    assert_eq!(
        job_errors(&v),
        vec![(code::INVALID_VALUE, "/tools/1/library_id".to_owned())]
    );
    let errs = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert!(errs[0].message.contains("`library`"), "{}", errs[0].message);

    // It is an id, under the rules of every id.
    for bad in ["", "   ", "two words", "fl\u{e4}ch", &"x".repeat(65)] {
        let mut v = job();
        v["tools"][1]["library"] = json!("Shop");
        v["tools"][1]["library_id"] = json!(bad);
        let errs = Job::from_json(&v.to_string(), &machines()).unwrap_err();
        let got: Vec<_> = errs
            .iter()
            .map(|e| (e.code, e.location.to_string()))
            .collect();
        assert_eq!(
            got,
            vec![(code::INVALID_VALUE, "/tools/1/library_id".to_owned())],
            "{bad}"
        );
        assert!(
            errs[0].message.contains("is not an id"),
            "{}",
            errs[0].message
        );
    }

    // The tool's own id says nothing: the field is left out for it.
    let mut v = job();
    let own = v["tools"][1]["id"].clone();
    v["tools"][1]["library"] = json!("Shop");
    v["tools"][1]["library_id"] = own;
    let errs = Job::from_json(&v.to_string(), &machines()).unwrap_err();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        (errs[0].code, errs[0].location.to_string()),
        (code::INVALID_VALUE, "/tools/1/library_id".to_owned())
    );
    assert!(
        errs[0].message.contains("leave the field out"),
        "{}",
        errs[0].message
    );
}
