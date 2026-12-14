//! Tests of the library set: which files are libraries, what each is called, and what a
//! refresh of a job's linked tools changes.

use super::*;
use serde_json::json;

fn library_text(name: Option<&str>, flute: f64) -> String {
    let mut v = json!({
        "schema": "pathcraft.tools/1",
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 7, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": flute, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            },
            "presets": [{ "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
                          "step_down": 1.5, "step_over": 2.4 }]
        }]
    });
    if let Some(n) = name {
        v["name"] = json!(n);
    }
    v.to_string()
}

fn file(source: &str, text: &str) -> LibraryFile {
    LibraryFile {
        source: source.to_owned(),
        bytes: Ok(text.as_bytes().to_vec()),
    }
}

fn names(set: &LibrarySet) -> Vec<&str> {
    set.libraries.iter().map(|l| l.name.as_str()).collect()
}

#[test]
fn libraries_come_in_file_name_order_under_their_names() {
    let set = assemble(vec![
        file(
            "/c/tool-libraries/b.json",
            &library_text(Some("Shop"), 20.0),
        ),
        file("/c/tool-libraries/a.json", &library_text(None, 20.0)),
    ]);
    assert_eq!(names(&set), ["a", "Shop"]);
    assert!(set.notices.is_empty(), "{:?}", set.notices);
    // The name a file goes by is its library's name from here on.
    assert_eq!(set.libraries[0].library.name.as_deref(), Some("a"));
    assert_eq!(set.libraries[0].source, "/c/tool-libraries/a.json");
}

#[test]
fn of_two_files_with_one_name_the_first_is_used_and_a_notice_names_both() {
    let set = assemble(vec![
        file("d/z.json", &library_text(Some("Shop"), 22.0)),
        file("d/shop.json", &library_text(Some("Shop"), 20.0)),
        // A file's own name clashes with a `name` just the same.
        file("d/Shop.json", &library_text(None, 21.0)),
    ]);
    assert_eq!(names(&set), ["Shop"]);
    assert_eq!(set.libraries[0].source, "d/Shop.json");
    assert_eq!(set.notices.len(), 2);
    for (notice, other) in set.notices.iter().zip(["d/shop.json", "d/z.json"]) {
        assert!(notice.contains(other), "{notice}");
        assert!(notice.contains("d/Shop.json"), "{notice}");
        assert!(
            notice.contains("`Shop`") && notice.contains("not used"),
            "{notice}"
        );
    }
}

#[test]
fn a_file_that_is_no_library_is_a_notice_and_the_others_load() {
    let long = vec![b' '; MAX_LIBRARY_BYTES + 1];
    let set = assemble(vec![
        file("d/a.json", "{ not json"),
        file(
            "d/b.json",
            "{\"schema\": \"pathcraft.recent/1\", \"files\": []}",
        ),
        LibraryFile {
            source: "d/c.json".into(),
            bytes: Ok(vec![0xff, 0xfe]),
        },
        LibraryFile {
            source: "d/d.json".into(),
            bytes: Ok(long),
        },
        LibraryFile {
            source: "d/e.json".into(),
            bytes: Err("permission denied".into()),
        },
        file("d/f.json", &library_text(Some("Good"), 20.0)),
    ]);
    assert_eq!(names(&set), ["Good"]);
    assert_eq!(set.notices.len(), 5, "{:?}", set.notices);
    for (notice, (source, why)) in set.notices.iter().zip([
        ("d/a.json", "no tool library"),
        ("d/b.json", "no tool library"),
        ("d/c.json", "not UTF-8"),
        ("d/d.json", "limited to"),
        ("d/e.json", "permission denied"),
    ]) {
        assert!(notice.contains(source) && notice.contains(why), "{notice}");
        assert!(notice.contains("left as it is"), "{notice}");
    }
}

#[test]
fn a_file_without_a_name_whose_file_name_gives_none_is_not_used() {
    let long = format!("d/{}.json", "x".repeat(MAX_NAME_CHARS + 1));
    let set = assemble(vec![
        file("d/.json", &library_text(None, 20.0)),
        file(&long, &library_text(None, 20.0)),
    ]);
    assert!(set.libraries.is_empty());
    assert_eq!(set.notices.len(), 2);
    assert!(set.notices.iter().all(|n| n.contains("give it a `name`")));
}

#[test]
fn more_files_than_the_cap_are_a_notice_and_the_first_by_name_are_read() {
    let files: Vec<LibraryFile> = (0..MAX_LIBRARY_FILES + 3)
        .map(|i| file(&format!("d/lib-{i:03}.json"), &library_text(None, 20.0)))
        .collect();
    let set = assemble(files);
    assert_eq!(set.libraries.len(), MAX_LIBRARY_FILES);
    assert_eq!(set.libraries[0].name, "lib-000");
    assert_eq!(set.notices.len(), 1);
    assert!(set.notices[0].contains(&format!("{} tool library files", MAX_LIBRARY_FILES + 3)));
}

#[test]
fn the_old_tools_json_is_my_tools_unless_it_has_a_name() {
    let lib = legacy(file("/c/tools.json", &library_text(None, 20.0))).unwrap();
    assert_eq!(lib.name, LEGACY_NAME);
    assert_eq!(lib.library.name.as_deref(), Some(LEGACY_NAME));
    let lib = legacy(file("/c/tools.json", &library_text(Some("Bench"), 20.0))).unwrap();
    assert_eq!(lib.name, "Bench");
    let why = legacy(file("/c/tools.json", "[]")).unwrap_err();
    assert!(
        why.contains("/c/tools.json") && why.contains("no tool library"),
        "{why}"
    );
}

#[test]
fn a_library_file_is_named_after_its_library() {
    let none = |_: &str| false;
    assert_eq!(file_stem("My tools", &none).as_deref(), Some("my-tools"));
    assert_eq!(
        file_stem("  Ø6 / Fräser! ", &none).as_deref(),
        Some("6-fr-ser")
    );
    assert_eq!(file_stem("…", &none).as_deref(), Some("library"));
    assert_eq!(file_stem("../../etc", &none).as_deref(), Some("etc"));
    let taken = |s: &str| s == "my-tools" || s == "my-tools-2";
    assert_eq!(file_stem("My tools", &taken).as_deref(), Some("my-tools-3"));
    assert_eq!(file_stem("My tools", &|_| true), None);
}

fn job(tools: serde_json::Value) -> Job {
    serde_json::from_value(json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": tools,
        "parts": [],
        "setups": []
    }))
    .unwrap()
}

fn job_tool(id: &str, flute: f64) -> serde_json::Value {
    json!({
        "id": id,
        "tool": {
            "number": 3, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": flute, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        },
        "presets": [{ "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
                      "step_down": 1.5, "step_over": 2.4 }]
    })
}

fn shop(flute: f64) -> Vec<LoadedLibrary> {
    assemble(vec![file(
        "d/shop.json",
        &library_text(Some("Shop"), flute),
    )])
    .libraries
}

#[test]
fn a_linked_tool_takes_its_library_tools_values_and_keeps_its_number() {
    let mut t = job_tool("flat6", 20.0);
    t["library"] = json!("Shop");
    let j = job(json!([t]));
    let plan = plan(&j, &shop(22.0));
    assert_eq!(plan.changes.len(), 1);
    let c = &plan.changes[0];
    assert_eq!(
        (c.index, c.library.as_str(), c.library_id.as_str()),
        (0, "Shop", "flat6")
    );
    assert_eq!(
        c.fields,
        [FieldChange {
            pointer: "/tool/flute_length".into(),
            text: "flute_length 20.0 → 22.0".into(),
        }]
    );
    // The library's T7 does not replace the job's T3; the link stays.
    assert_eq!(c.entry.tool.number, 3);
    assert_eq!(c.entry.tool.flute_length, 22.0);
    assert_eq!(c.entry.library.as_deref(), Some("Shop"));
    assert!(plan.missing_libraries.is_empty() && plan.missing_tools.is_empty());
}

#[test]
fn a_tool_equal_to_its_library_tool_and_one_without_a_library_are_no_change() {
    let mut linked = job_tool("flat6", 20.0);
    linked["library"] = json!("Shop");
    // The job's own tool has the library tool's id and other values: it is not linked.
    let own = job_tool("own", 5.0);
    let plan = plan(&job(json!([linked, own])), &shop(20.0));
    assert_eq!(plan, SyncPlan::default());
}

#[test]
fn a_renamed_copy_is_linked_by_its_library_id() {
    let mut t = job_tool("flat6-2", 20.0);
    t["library"] = json!("Shop");
    t["library_id"] = json!("flat6");
    let plan = plan(&job(json!([t])), &shop(25.0));
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(plan.changes[0].library_id, "flat6");
    assert_eq!(plan.changes[0].entry.id, "flat6-2");
    assert_eq!(plan.changes[0].entry.library_id.as_deref(), Some("flat6"));
}

#[test]
fn a_missing_library_and_a_missing_library_tool_are_named() {
    let mut a = job_tool("a", 20.0);
    a["library"] = json!("Elsewhere");
    let mut b = job_tool("b", 20.0);
    b["library"] = json!("Elsewhere");
    b["tool"]["number"] = json!(4);
    let mut c = job_tool("gone", 20.0);
    c["library"] = json!("Shop");
    c["tool"]["number"] = json!(5);
    let plan = plan(&job(json!([a, b, c])), &shop(22.0));
    assert!(plan.changes.is_empty());
    assert_eq!(
        plan.missing_libraries,
        BTreeMap::from([("Elsewhere".to_owned(), vec!["a".to_owned(), "b".to_owned()])])
    );
    assert_eq!(
        plan.missing_tools,
        [MissingTool {
            index: 2,
            tool: "gone".into(),
            library: "Shop".into(),
            library_id: "gone".into(),
        }]
    );
}

#[test]
fn preset_changes_are_told_by_material() {
    let mut t = job_tool("flat6", 20.0);
    t["library"] = json!("Shop");
    t["presets"] = json!([
        { "material": "aluminium", "rpm": 12000, "cut": 1500, "plunge": 500,
          "step_down": 1.5, "step_over": 2.4 },
        { "material": { "wood": { "kind": "oak" } }, "rpm": 16000, "cut": 3000, "plunge": 900,
          "step_down": 6, "step_over": 2.4 }
    ]);
    let mut lib: serde_json::Value =
        serde_json::from_str(&library_text(Some("Shop"), 20.0)).unwrap();
    lib["tools"][0]["presets"]
        .as_array_mut()
        .unwrap()
        .push(json!(
            { "rpm": 10000, "cut": 900, "plunge": 300, "step_down": 1, "step_over": 2 }
        ));
    let libs = assemble(vec![file("d/shop.json", &lib.to_string())]).libraries;
    let plan = plan(&job(json!([t])), &libs);
    let texts: Vec<(&str, &str)> = plan.changes[0]
        .fields
        .iter()
        .map(|f| (f.pointer.as_str(), f.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            ("/presets/0/cut", "presets[aluminium].cut 1500.0 → 1800.0"),
            ("/presets", "the preset for default added"),
            ("/presets", "the preset for wood (oak) removed"),
        ]
    );
    assert_eq!(plan.changes[0].entry.presets.len(), 2);
}

#[test]
fn a_changed_cutter_kind_and_holder_are_told_field_by_field() {
    let mut t = job_tool("flat6", 20.0);
    t["library"] = json!("Shop");
    let mut lib: serde_json::Value =
        serde_json::from_str(&library_text(Some("Shop"), 20.0)).unwrap();
    lib["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 6 });
    lib["tools"][0]["tool"]["measured_d"] = json!(5.96);
    let libs = assemble(vec![file("d/shop.json", &lib.to_string())]).libraries;
    let plan = plan(&job(json!([t])), &libs);
    let texts: Vec<&str> = plan.changes[0]
        .fields
        .iter()
        .map(|f| f.text.as_str())
        .collect();
    assert_eq!(texts, ["cutter.kind flat → ball", "measured_d none → 5.96"]);
}

#[test]
fn an_old_library_not_copied_yet_joins_the_folders_under_a_free_name() {
    let folder = || {
        assemble(vec![file(
            "d/my-tools.json",
            &library_text(Some("My tools"), 22.0),
        )])
    };
    let old = |flute| legacy(file("/c/tools.json", &library_text(None, flute))).unwrap();
    // Another library has its name: it is told apart by where it came from.
    let set = with_legacy(folder(), old(20.0));
    assert_eq!(names(&set), ["My tools", "My tools (tools.json)"]);
    assert_eq!(
        set.libraries[1].library.name.as_deref(),
        Some("My tools (tools.json)")
    );
    assert!(set.notices.is_empty());
    // The folder's library is its copy already: nothing is added.
    assert_eq!(with_legacy(folder(), old(22.0)), folder());
    // No clash: its own name.
    assert_eq!(
        names(&with_legacy(LibrarySet::default(), old(20.0))),
        ["My tools"]
    );
    let taken = |n: &str| n == "My tools" || n == "My tools (tools.json)";
    assert_eq!(
        legacy_name("My tools", &taken).as_deref(),
        Some("My tools (tools.json) 2")
    );
    assert_eq!(legacy_name("My tools", &|_| true), None);
}

#[test]
fn names_are_compared_as_written_and_carry_no_outer_space() {
    let set = assemble(vec![
        file("d/a.json", &library_text(Some("Shop"), 20.0)),
        file("d/b.json", &library_text(Some("shop"), 20.0)),
        file("d/c.json", &library_text(Some("Shop "), 20.0)),
        file("d/ d.json", &library_text(None, 20.0)),
    ]);
    assert_eq!(names(&set), ["Shop", "shop"]);
    assert_eq!(set.notices.len(), 2, "{:?}", set.notices);
    assert!(set.notices.iter().any(|n| n.contains("d/c.json")));
    assert!(
        set.notices
            .iter()
            .any(|n| n.contains("d/ d.json") && n.contains("space"))
    );
}

#[test]
fn a_library_file_is_never_named_after_a_windows_device() {
    let none = |_: &str| false;
    for (name, stem) in [
        ("CON", "con-2"),
        ("aux", "aux-2"),
        ("Com1", "com1-2"),
        ("LPT9", "lpt9-2"),
        ("nul", "nul-2"),
    ] {
        assert_eq!(file_stem(name, &none).as_deref(), Some(stem), "{name}");
    }
    assert_eq!(file_stem("com", &none).as_deref(), Some("com"));
    assert_eq!(file_stem("com10", &none).as_deref(), Some("com10"));
}

#[test]
fn a_changed_preset_is_located_where_the_refreshed_job_has_it() {
    let mut t = job_tool("flat6", 20.0);
    t["library"] = json!("Shop");
    // The job has the default preset first; the library has aluminium first.
    t["presets"] = json!([
        { "rpm": 10000, "cut": 900, "plunge": 300, "step_down": 1, "step_over": 2 },
        { "material": "aluminium", "rpm": 12000, "cut": 1500, "plunge": 500,
          "step_down": 1.5, "step_over": 2.4 }
    ]);
    let mut lib: serde_json::Value =
        serde_json::from_str(&library_text(Some("Shop"), 20.0)).unwrap();
    lib["tools"][0]["presets"]
        .as_array_mut()
        .unwrap()
        .push(json!(
            { "rpm": 10000, "cut": 900, "plunge": 300, "step_down": 1, "step_over": 2 }
        ));
    let libs = assemble(vec![file("d/shop.json", &lib.to_string())]).libraries;
    let plan = plan(&job(json!([t])), &libs);
    assert_eq!(
        plan.changes[0].fields,
        [FieldChange {
            pointer: "/presets/0/cut".into(),
            text: "presets[aluminium].cut 1500.0 → 1800.0".into(),
        }]
    );
    assert_eq!(plan.changes[0].entry.presets[0].cut, 1800.0);

    // The same presets in another order are one change.
    let mut t = job_tool("flat6", 20.0);
    t["library"] = json!("Shop");
    t["presets"] = json!([
        { "rpm": 10000, "cut": 900, "plunge": 300, "step_down": 1, "step_over": 2 },
        { "material": "aluminium", "rpm": 12000, "cut": 1800, "plunge": 500,
          "step_down": 1.5, "step_over": 2.4 }
    ]);
    let plan = super::plan(&job(json!([t])), &libs);
    assert_eq!(plan.changes[0].fields.len(), 1);
    assert_eq!(plan.changes[0].fields[0].text, "the order of the presets");
}
