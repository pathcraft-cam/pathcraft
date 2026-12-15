//! M2i.6: the tool libraries through the shell: the folder's files under their names, the old
//! `tools.json` copied into it once with a notice and never touched, the demo tools of a fresh
//! installation stored with their first change, and the stores the library window builds on.

use super::*;
use crate::files::Settings as _;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;

const MY_TOOLS: &str = "tool-libraries/my-tools.json";

fn tool(id: &str, flute: f64) -> Value {
    json!({
        "id": id,
        "tool": {
            "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
            "flute_length": flute, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true
        }
    })
}

fn library_bytes(name: Option<&str>, tools: Vec<Value>) -> Vec<u8> {
    let mut v = json!({ "schema": "pathcraft.tools/1", "tools": tools });
    if let Some(n) = name {
        v["name"] = json!(n);
    }
    v.to_string().into_bytes()
}

/// A shell started over the settings `files` (name, bytes).
fn start(files: &[(&str, Vec<u8>)]) -> (Harness<'static, Shell>, MemSettings) {
    let settings = MemSettings::default();
    for (name, bytes) in files {
        settings
            .store
            .borrow_mut()
            .insert((*name).to_owned(), bytes.clone());
    }
    (restart(&settings), settings)
}

/// A new shell over the same settings: the next start of the app.
fn restart(settings: &MemSettings) -> Harness<'static, Shell> {
    let engine = EngineDispatch::over(Box::new(SharedHost::default()), library());
    let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings.clone()));
    let mut h = harness_sized(shell, TALL);
    h.run();
    h
}

fn names(h: &Harness<'static, Shell>) -> Vec<String> {
    h.state()
        .libraries()
        .iter()
        .map(|l| l.name.clone())
        .collect()
}

fn stored(settings: &MemSettings, name: &str) -> Option<Value> {
    let b = settings.store.borrow().get(name).cloned()?;
    serde_json::from_slice(&b).ok()
}

#[test]
fn the_old_tools_json_is_copied_once_with_a_notice_and_kept() {
    let old = library_bytes(None, vec![tool("flat6", 20.0)]);
    let (h, settings) = start(&[("tools.json", old.clone())]);
    assert_eq!(names(&h), ["My tools"]);
    let lib = &h.state().libraries()[0];
    assert_eq!(lib.file.as_deref(), Some(MY_TOOLS));
    assert_eq!(lib.origin, Origin::Stored);
    assert_eq!(lib.tools[0]["id"], "flat6");
    assert!(lib.writable);
    // The single-library actions see it.
    assert_eq!(h.state().tool_library().tools.len(), 1);
    assert_eq!(h.state().tool_library().origin, Origin::Stored);
    let copy = stored(&settings, MY_TOOLS).unwrap();
    assert_eq!(copy["name"], "My tools");
    assert_eq!(copy["tools"][0]["id"], "flat6");
    // The old file is as it was.
    assert_eq!(settings.store.borrow().get("tools.json"), Some(&old));
    let notices = h.state().notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].contains("tools.json was copied to tool-libraries/my-tools.json")
            && notices[0].contains("`My tools`")
            && notices[0].contains("kept as it is"),
        "{}",
        notices[0]
    );

    // The next start reads the folder: no copy, no notice, even after the old file changed.
    settings
        .store
        .borrow_mut()
        .insert("tools.json".into(), library_bytes(None, vec![]));
    let h = restart(&settings);
    assert_eq!(names(&h), ["My tools"]);
    assert_eq!(h.state().libraries()[0].tools.len(), 1);
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
}

/// The first start cannot read tools.json (a permission, a lock, a network home): a notice.
/// The user saves a tool, which makes the folder. The next start still copies the old
/// library, beside the one saved since, under a name of its own.
#[test]
fn a_first_start_that_cannot_read_the_old_library_copies_it_later() {
    let old = library_bytes(None, vec![tool("flat6", 20.0)]);
    let settings = MemSettings::default();
    settings
        .store
        .borrow_mut()
        .insert("tools.json".into(), old.clone());
    settings.unreadable.borrow_mut().push("tools.json".into());
    let mut h = restart(&settings);
    assert!(names(&h).is_empty());
    assert_eq!(h.state().tool_library().origin, Origin::Unreadable);
    let notice = h.state().notices().join("\n");
    assert!(
        notice.contains("tools.json")
            && notice.contains("permission denied")
            && notice.contains("the next start tries again"),
        "{notice}"
    );
    // A tool saved meanwhile makes the folder and a library "My tools".
    assert!(
        h.state_mut()
            .store_first_library(vec![tool("mine", 9.0)], "saved".into())
    );
    assert!(stored(&settings, MY_TOOLS).is_some());
    assert!(settings.store.borrow().get("tools.json.copied").is_none());
    // Still unreadable: said again at every start.
    let h = restart(&settings);
    assert_eq!(names(&h), ["My tools"]);
    assert!(h.state().notices().join("\n").contains("permission denied"));

    settings.unreadable.borrow_mut().clear();
    let h = restart(&settings);
    // In the order of their files (`my-tools-tools-json.json`, `my-tools.json`).
    assert_eq!(names(&h), ["My tools (tools.json)", "My tools"]);
    let copy = h.state().library("My tools (tools.json)").unwrap();
    assert_eq!(copy.tools[0]["id"], "flat6");
    assert_eq!(
        copy.file.as_deref(),
        Some("tool-libraries/my-tools-tools-json.json")
    );
    assert_eq!(
        h.state().library("My tools").unwrap().tools[0]["id"],
        "mine"
    );
    assert!(h.state().notices().join("\n").contains("was copied"));
    assert!(settings.store.borrow().get("tools.json.copied").is_some());
    assert_eq!(settings.store.borrow().get("tools.json"), Some(&old));
    // Once: the next start copies nothing and says nothing.
    let h = restart(&settings);
    assert_eq!(names(&h).len(), 2);
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
}

/// A folder that is there without the copy (made by hand, or by a start that stopped between
/// making it and writing the copy) does not skip the copy; a folder that holds the copy
/// without the note is only noted, not copied twice.
#[test]
fn a_folder_without_the_copy_does_not_skip_it() {
    let old = library_bytes(None, vec![tool("flat6", 20.0)]);
    let (h, settings) = start(&[]);
    drop(h);
    settings
        .store
        .borrow_mut()
        .insert("tools.json".into(), old.clone());
    settings.folders.borrow_mut().push("tool-libraries".into());
    let h = restart(&settings);
    assert_eq!(names(&h), ["My tools"]);
    assert_eq!(h.state().libraries()[0].file.as_deref(), Some(MY_TOOLS));
    assert!(settings.store.borrow().get("tools.json.copied").is_some());

    // The note lost (the start stopped before writing it): the copy is there, so it is
    // noted, and nothing is copied again.
    settings.store.borrow_mut().remove("tools.json.copied");
    let h = restart(&settings);
    assert_eq!(names(&h), ["My tools"]);
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
    assert!(settings.store.borrow().get("tools.json.copied").is_some());
    assert_eq!(
        settings.names(LIBRARY_DIR).unwrap().unwrap(),
        ["my-tools.json"]
    );
}

/// The library the single-library actions work on stays the same one when a library whose
/// file sorts before it is added.
#[test]
fn the_library_shown_stays_when_another_is_added() {
    let (mut h, settings) = start(&[(
        "tool-libraries/my-tools.json",
        library_bytes(Some("My tools"), vec![tool("flat6", 20.0)]),
    )]);
    assert!(h.state_mut().add_library("Aluminium"));
    assert_eq!(names(&h), ["Aluminium", "My tools"]);
    assert_eq!(h.state().tool_library().tools.len(), 1);
    assert!(
        h.state_mut()
            .store_first_library(vec![tool("flat6", 20.0), tool("b", 3.0)], "s".into())
    );
    assert_eq!(
        stored(&settings, MY_TOOLS).unwrap()["tools"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        stored(&settings, "tool-libraries/aluminium.json").unwrap()["tools"],
        json!([])
    );
    // A rename keeps it shown.
    assert!(h.state_mut().rename_library("My tools", "Bench"));
    assert_eq!(h.state().tool_library().tools.len(), 2);
}

#[test]
fn an_old_library_with_a_name_keeps_it() {
    let (h, settings) = start(&[("tools.json", library_bytes(Some("Bench"), vec![]))]);
    assert_eq!(names(&h), ["Bench"]);
    // Its file is named after it.
    assert_eq!(
        stored(&settings, "tool-libraries/bench.json").unwrap()["name"],
        "Bench"
    );
}

#[test]
fn an_emptied_folder_does_not_bring_the_copy_back() {
    let old = library_bytes(None, vec![tool("flat6", 20.0)]);
    let (_, settings) = start(&[("tools.json", old.clone())]);
    settings.store.borrow_mut().remove(MY_TOOLS);
    settings.folders.borrow_mut().push("tool-libraries".into());
    let h = restart(&settings);
    assert!(names(&h).is_empty());
    assert!(h.state().tool_library().tools.is_empty());
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
    assert!(stored(&settings, MY_TOOLS).is_none());
    assert_eq!(settings.store.borrow().get("tools.json"), Some(&old));
}

#[test]
fn a_copy_that_cannot_be_written_is_shown_and_tried_again() {
    let old = library_bytes(None, vec![tool("flat6", 20.0)]);
    let settings = MemSettings::default();
    settings
        .store
        .borrow_mut()
        .insert("tools.json".into(), old.clone());
    *settings.fail.borrow_mut() = Some("disk full".into());
    let h = restart(&settings);
    assert_eq!(names(&h), ["My tools"]);
    assert_eq!(h.state().libraries()[0].file, None);
    assert_eq!(h.state().libraries()[0].tools.len(), 1);
    let notice = h.state().notices().join("\n");
    assert!(
        notice.contains("could not be copied") && notice.contains("disk full"),
        "{notice}"
    );
    assert!(stored(&settings, MY_TOOLS).is_none());

    *settings.fail.borrow_mut() = None;
    let h = restart(&settings);
    assert_eq!(h.state().libraries()[0].file.as_deref(), Some(MY_TOOLS));
    assert!(stored(&settings, MY_TOOLS).is_some());
    assert_eq!(settings.store.borrow().get("tools.json"), Some(&old));
}

#[test]
fn an_old_file_that_is_no_library_is_not_copied() {
    let (h, settings) = start(&[("tools.json", b"{ not json".to_vec())]);
    assert!(names(&h).is_empty());
    assert_eq!(h.state().tool_library().origin, Origin::Unreadable);
    let notice = h.state().notices().join("\n");
    assert!(
        notice.contains("tools.json") && notice.contains("not copied"),
        "{notice}"
    );
    assert_eq!(settings.store.borrow().len(), 1);
    assert_eq!(settings.names(LIBRARY_DIR), Ok(None));
}

#[test]
fn a_fresh_installation_stores_the_demo_tools_with_their_first_change() {
    let (mut h, settings) = start(&[]);
    assert_eq!(names(&h), ["My tools"]);
    let lib = h.state().libraries()[0].clone();
    assert_eq!((lib.file.as_deref(), lib.origin), (None, Origin::Demo));
    assert!(settings.store.borrow().is_empty());
    let mut tools = lib.tools.clone();
    tools.push(tool("mine", 12.0));
    assert!(
        h.state_mut()
            .store_library_tools("My tools", tools, "added".into())
    );
    let lib = &h.state().libraries()[0];
    assert_eq!(
        (lib.file.as_deref(), lib.origin),
        (Some(MY_TOOLS), Origin::Stored)
    );
    let file = stored(&settings, MY_TOOLS).unwrap();
    assert_eq!(file["name"], "My tools");
    assert_eq!(file["tools"].as_array().unwrap().len(), lib.tools.len());
    assert_eq!(names(&restart(&settings)), ["My tools"]);
}

#[test]
fn the_folders_libraries_load_under_unique_names() {
    let (h, _) = start(&[
        (
            "tool-libraries/b.json",
            library_bytes(Some("Shop"), vec![tool("a", 20.0)]),
        ),
        ("tool-libraries/a.json", library_bytes(None, vec![])),
        ("tool-libraries/c.json", library_bytes(Some("Shop"), vec![])),
        ("tool-libraries/readme.txt", b"not a library".to_vec()),
        ("tool-libraries/broken.json", b"[]".to_vec()),
        // The old file is not read once it is noted as copied.
        ("tools.json", library_bytes(Some("Old"), vec![])),
        ("tools.json.copied", b"copied".to_vec()),
    ]);
    assert_eq!(names(&h), ["a", "Shop"]);
    assert_eq!(
        h.state().library("Shop").unwrap().file.as_deref(),
        Some("tool-libraries/b.json")
    );
    assert_eq!(h.state().library("Shop").unwrap().tools.len(), 1);
    assert!(h.state().library("Old").is_none());
    let notices = h.state().notices();
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(
        notices[0].contains("tool-libraries/broken.json"),
        "{}",
        notices[0]
    );
    assert!(
        notices[1].contains("tool-libraries/c.json")
            && notices[1].contains("tool-libraries/b.json")
            && notices[1].contains("`Shop`"),
        "{}",
        notices[1]
    );
}

#[test]
fn a_store_goes_to_the_librarys_own_file_and_a_bad_one_changes_nothing() {
    let (mut h, settings) = start(&[
        ("tool-libraries/a.json", library_bytes(Some("A"), vec![])),
        (
            "tool-libraries/b.json",
            library_bytes(Some("B"), vec![tool("b", 20.0)]),
        ),
    ]);
    let a_before = settings
        .store
        .borrow()
        .get("tool-libraries/a.json")
        .cloned();
    assert!(h.state_mut().store_library_tools(
        "B",
        vec![tool("b", 25.0), tool("c", 9.0)],
        "ok".into()
    ));
    assert_eq!(h.state().library("B").unwrap().tools.len(), 2);
    let file = stored(&settings, "tool-libraries/b.json").unwrap();
    assert_eq!(file["name"], "B");
    assert_eq!(file["tools"][0]["tool"]["flute_length"], 25.0);
    assert_eq!(
        settings
            .store
            .borrow()
            .get("tool-libraries/a.json")
            .cloned(),
        a_before
    );

    // Two tools with one id: refused by tools.check, nothing written, the library as it was.
    let b_before = settings
        .store
        .borrow()
        .get("tool-libraries/b.json")
        .cloned();
    assert!(!h.state_mut().store_library_tools(
        "B",
        vec![tool("x", 1.0), tool("x", 2.0)],
        "no".into()
    ));
    assert_eq!(h.state().library("B").unwrap().tools.len(), 2);
    assert_eq!(
        settings
            .store
            .borrow()
            .get("tool-libraries/b.json")
            .cloned(),
        b_before
    );
    // No such library; a store that fails.
    assert!(!h.state_mut().store_library_tools("C", vec![], "no".into()));
    *settings.fail.borrow_mut() = Some("disk full".into());
    assert!(!h.state_mut().store_library_tools("B", vec![], "no".into()));
    assert_eq!(h.state().library("B").unwrap().tools.len(), 2);
    assert!(h.state().problem_lines().join("\n").contains("disk full"));
}

#[test]
fn libraries_are_added_and_renamed_under_unique_names() {
    let (mut h, settings) = start(&[(
        "tool-libraries/shop-tools.json",
        library_bytes(Some("Other"), vec![tool("a", 20.0)]),
    )]);
    assert!(h.state_mut().add_library("Shop tools"));
    assert_eq!(names(&h), ["Shop tools", "Other"]);
    // The file is named after the library, beside the one that has that name already.
    let file = "tool-libraries/shop-tools-2.json";
    assert_eq!(
        h.state().library("Shop tools").unwrap().file.as_deref(),
        Some(file)
    );
    assert_eq!(stored(&settings, file).unwrap()["name"], "Shop tools");
    assert!(!h.state_mut().add_library("Other"));
    assert!(!h.state_mut().add_library("   "));
    assert!(!h.state_mut().add_library(&"x".repeat(200)));
    assert_eq!(names(&h), ["Shop tools", "Other"]);

    assert!(h.state_mut().rename_library("Other", "Bench"));
    assert_eq!(names(&h), ["Shop tools", "Bench"]);
    let renamed = stored(&settings, "tool-libraries/shop-tools.json").unwrap();
    assert_eq!(renamed["name"], "Bench");
    assert_eq!(renamed["tools"][0]["id"], "a");
    assert!(!h.state_mut().rename_library("Bench", "Shop tools"));
    assert!(!h.state_mut().rename_library("Nope", "New"));
    assert!(h.state_mut().rename_library("Bench", "Bench"));
    // The next start has them in the same order, that of their file names.
    assert_eq!(names(&restart(&settings)), ["Shop tools", "Bench"]);
}

#[test]
fn reloading_reads_what_was_written_outside_the_shell() {
    let (mut h, settings) = start(&[("tool-libraries/a.json", library_bytes(Some("A"), vec![]))]);
    settings.store.borrow_mut().insert(
        "tool-libraries/b.json".into(),
        library_bytes(Some("B"), vec![]),
    );
    assert_eq!(names(&h), ["A"]);
    h.state_mut().reload_libraries();
    assert_eq!(names(&h), ["A", "B"]);
}

#[test]
fn without_a_settings_store_the_demo_library_cannot_be_stored() {
    let engine = EngineDispatch::over(Box::new(SharedHost::default()), library());
    let mut h = harness_sized(Shell::new(Box::new(engine)), TALL);
    h.run();
    assert_eq!(names(&h), ["My tools"]);
    assert!(!h.state().libraries()[0].writable);
    assert!(
        !h.state_mut()
            .store_library_tools("My tools", vec![], "no".into())
    );
    assert!(!h.state_mut().add_library("New"));
}

/// Two libraries hold a tool of one id. The window keeps a tool's untouched form only while
/// that tool is shown: by its library and id, so the form of the other library's tool of the
/// same id goes.
#[test]
fn a_clean_form_is_kept_by_library_and_id() {
    use crate::tool_library::edit::form_key;
    let (mut h, _) = start(&[
        (
            "tool-libraries/a.json",
            library_bytes(Some("A"), vec![tool("flat6", 20.0)]),
        ),
        (
            "tool-libraries/b.json",
            library_bytes(Some("B"), vec![tool("flat6", 25.0)]),
        ),
    ]);
    let shell = h.state_mut();
    assert!(shell.library_form("A", "flat6").is_some());
    assert!(shell.library_form("B", "flat6").is_some());
    let keys =
        |shell: &Shell| -> Vec<String> { shell.tool_library().forms.keys().cloned().collect() };
    assert_eq!(
        keys(shell),
        [form_key("A", "flat6"), form_key("B", "flat6")]
    );
    shell.prune_library_forms(Some(("B", "flat6")));
    assert_eq!(keys(shell), [form_key("B", "flat6")]);
    shell.prune_library_forms(None);
    assert!(keys(shell).is_empty());
}
