//! M2b.25: the user's tool library through the shell: the demo tools on a fresh installation,
//! the library kept in the settings store and read back, unreadable libraries as notices
//! (never a panic) and kept before they are replaced, a library tool copied into the job (the
//! job validating and a new operation taking the tool's preset), and a job tool and its preset
//! saved back.

use super::*;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");
/// The demo flat end mill's row in the tool library window (M2d.8).
const FLAT: &str = "Library tool flat6.35";

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
}

impl Fixture {
    /// The shell over the corpus 07 files and a settings store holding `stored` as the tool
    /// library (or nothing); `None` for `settings` runs it without a store.
    fn new(stored: Option<&[u8]>) -> Fixture {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
        let settings = MemSettings::over(&files);
        if let Some(b) = stored {
            settings
                .store
                .borrow_mut()
                .insert(LIBRARY_NAME.into(), b.to_vec());
        }
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        Fixture { h, settings }
    }

    fn without_store() -> Harness<'static, Shell> {
        let files = SharedHost::with(&[(JOB, POCKET_JOB)]);
        let engine = EngineDispatch::over(Box::new(files), library());
        let mut h = harness_sized(Shell::new(Box::new(engine)), TALL);
        h.run();
        h
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    /// Opens the corpus pocket job (aluminium stock, tool flat6 T1).
    fn open_job(&mut self) {
        let r = self
            .h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        self.h.state_mut().refresh();
        self.h.run();
    }

    /// Opens the tool library window from the Job tab (M2d.8).
    fn window(&mut self) {
        self.click("Job");
        self.click(OPEN);
        assert!(self.h.state().library_window_open());
    }

    /// Closes the window, so the job tree and the inspector take clicks again.
    fn close(&mut self) {
        self.click(CLOSE);
        assert!(!self.h.state().library_window_open());
    }

    fn lib(&self) -> &ToolLibrary {
        self.h.state().tool_library()
    }

    fn stored(&self) -> Option<Value> {
        let b = self.settings.store.borrow().get(LIBRARY_NAME).cloned()?;
        serde_json::from_slice(&b).ok()
    }

    fn job(&self) -> Value {
        self.h.state().job().cloned().unwrap_or_default()
    }

    fn ran(&self) -> Vec<String> {
        self.h
            .state()
            .log()
            .iter()
            .map(|r| r.id.clone())
            .filter(|id| id != "job.get" && id != "view.scene")
            .collect()
    }

    fn codes(&self) -> Vec<String> {
        self.h
            .state()
            .messages()
            .current()
            .iter()
            .map(|m| m.code.clone())
            .collect()
    }
}

#[test]
fn the_limit_is_the_formats() {
    assert_eq!(MAX_LIBRARY_BYTES, pathcraft_job::MAX_LIBRARY_BYTES);
    assert_eq!(TOOLS_SCHEMA, pathcraft_job::TOOLS_SCHEMA);
    assert_eq!(DEMO_NOTE, pathcraft_job::DEMO_NOTE);
}

/// A missing library gives the demo tools, each marked as demo data in the window; nothing is
/// stored until the user changes the library.
#[test]
fn a_fresh_installation_shows_the_demo_tools() {
    let mut f = Fixture::new(None);
    assert_eq!(f.lib().origin, Origin::Demo);
    assert_eq!(f.lib().tools.len(), 7);
    assert!(f.lib().tools.iter().all(is_demo));
    assert!(f.stored().is_none());
    assert!(f.h.state().problem_lines().is_empty());
    f.open_job();
    f.window();
    f.h.get_by_label_contains("Demo tools: demo values: check against your tool maker's figures");
    f.click(FLAT);
    f.h.get_by_label("Demo tool: demo values: check against your tool maker's figures");
    f.h.get_by_label_contains("aluminium (demo values)");
    f.h.get_by_label_contains("plastic (acrylic) (demo values)");
    // The 3 mm end mill says why it has no presets.
    f.click("Library tool flat3");
    f.h.get_by_label("None: the feeds are typed in each operation.");
    f.h.get_by_label_contains("cover end mills from 1/4 in");
    // The cone kinds show their angle and tip as fields, and say what they are for: the V-bit
    // and the engraver engrave (M5.3), no operation takes the chamfer mill yet.
    for (row, angle, tip, tip_value) in [
        ("vbit90", "90", "Tip diameter (mm)", "0"),
        ("chamfer90", "90", "Tip diameter (mm)", "1"),
        ("engraver30", "30", "Tip flat (mm)", "0.2"),
    ] {
        f.click(&format!("Library tool {row}"));
        let value = |label: &str| f.h.get_by_label(label).value();
        assert_eq!(
            value("Included angle (deg)").as_deref(),
            Some(angle),
            "{row}"
        );
        assert_eq!(value(tip).as_deref(), Some(tip_value), "{row}");
        f.h.get_by_label_contains(if row == "chamfer90" {
            "every operation refuses it"
        } else {
            "for engraving"
        });
    }
}

/// Without a settings store the demo tools still show; nothing can be saved, and the buttons
/// say why.
#[test]
fn without_a_store_the_library_is_not_kept() {
    let mut h = Fixture::without_store();
    assert_eq!(h.state().tool_library().origin, Origin::Demo);
    assert!(h.state().library_kept().is_err());
    h.state_mut()
        .call("job.open", json!({ "path": JOB }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    Script::new(&mut h).click("Job");
    Script::new(&mut h).click(OPEN);
    h.get_by_label_contains("the tool library cannot be kept");
    Script::new(&mut h).click(FLAT);
    assert!(h.get_by_label(edit::DELETE).accesskit_node().is_disabled());
}

/// The library round trip: a demo tool copied into the job (from the library) and changed in
/// the job's inspector, which changes the library tool; the store holds a
/// pathcraft.tools/1 file, and a new shell over the same store reads the same library.
#[test]
fn the_library_is_kept_and_read_back() {
    let mut f = Fixture::new(None);
    f.open_job();
    f.window();
    f.click(FLAT);
    f.click("Add to job");
    // The window stays open, and says the job holds the tool now.
    f.h.get_by_label("In this job as T2 flat6.35: from My tools");
    f.close();
    let job = f.job();
    let added = &job["tools"][1];
    assert_eq!(added["id"], "flat6.35");
    // T2 is free in the job (flat6 is T1), so the tool keeps it.
    assert_eq!(added["tool"]["number"], 2);
    // The tool's own demo mark and notes stay in the library; its presets keep theirs.
    assert!(added.get("demo").is_none() && added.get("notes").is_none());
    assert!(added["presets"].as_array().unwrap().iter().all(is_demo));
    // The copy is selected in the job tree.
    assert_eq!(
        f.h.state().selection(),
        &crate::Selection::Tool("flat6.35".into())
    );
    // From the library: nothing to save back, so no button offers it.
    let mine = Link::From {
        library: "My tools".to_owned(),
    };
    assert_eq!(f.h.state().tool_link("flat6.35"), Some(mine.clone()));
    assert_eq!(added["library"], "My tools");
    assert!(f.h.query_by_label("Save to library").is_none());

    // Renamed in the job: the library's tool takes the name, and is the user's now (M2i.7).
    Script::new(&mut f.h).type_into("Tool description", "my 1/4 in end mill");
    f.click("Apply tool");
    assert_eq!(
        f.ran()[f.ran().len() - 3..],
        ["job.validate", "tools.check", "job.edit"]
    );
    assert_eq!(f.h.state().tool_link("flat6.35"), Some(mine));
    assert!(
        f.codes().contains(&code::LIBRARY_SAVED.to_owned()),
        "{:?}",
        f.codes()
    );
    assert_eq!(f.lib().origin, Origin::Stored);
    let stored = f.stored().unwrap();
    assert_eq!(stored["schema"], TOOLS_SCHEMA);
    let saved = &stored["tools"][1];
    assert_eq!(saved["tool"]["name"], "my 1/4 in end mill");
    assert!(saved.get("demo").is_none() && saved.get("notes").is_none());
    // The untouched presets keep their demo marks.
    assert!(saved["presets"].as_array().unwrap().iter().all(is_demo));
    // The other demo tools stay as they were, the cone kinds' fields too.
    assert!(is_demo(&stored["tools"][0]) && is_demo(&stored["tools"][2]));
    let demo = serde_json::to_value(pathcraft_job::demo_library()).unwrap();
    assert_eq!(
        stored["tools"].as_array().unwrap()[4..],
        demo["tools"].as_array().unwrap()[4..]
    );
    assert_eq!(stored["tools"][4]["tool"]["cutter"]["kind"], "vbit");

    // A new shell over the same store reads the same library.
    let bytes = f
        .settings
        .store
        .borrow()
        .get(LIBRARY_NAME)
        .cloned()
        .unwrap();
    let again = Fixture::new(Some(&bytes));
    assert_eq!(again.lib().origin, Origin::Stored);
    assert_eq!(again.lib().tools, f.lib().tools);
    // The stored files are read with the engine's library reader (`libraries.rs`); only a
    // fresh installation asks `tools.load` for the demo tools.
    assert_eq!(again.ran(), ["command.list", "machine.list"]);
}

/// A library tool copied into the job keeps M2b.4's defaults working: the job validates, and a
/// new pocket with the tool on aluminium stock takes its preset, saying it is demo data.
#[test]
fn a_copied_tool_feeds_new_operations() {
    let mut f = Fixture::new(None);
    f.open_job();
    f.window();
    // Twice: the job holds the library tool after the first, so the second copies nothing
    // and selects the copy (M2i.7).
    f.click(FLAT);
    f.click("Add to job");
    let steps = f.undo_steps();
    f.click(FLAT);
    f.click("Add to job");
    f.close();
    let job = f.job();
    assert_eq!(f.tool_ids(), ["flat6", "flat6.35"]);
    assert_eq!(f.undo_steps(), steps);
    assert_eq!(
        f.h.state().selection(),
        &crate::Selection::Tool("flat6.35".into())
    );
    let v = f.h.state_mut().call("job.validate", json!({ "job": job }));
    assert!(v.is_ok(), "{v:?}");

    f.click("Toolpaths");
    f.click("Add pocket");
    Script::new(&mut f.h).choose("Tool", "flat6.35");
    let value = |h: &Harness<'_, Shell>, label: &str| h.get_by_label(label).value();
    assert_eq!(value(&f.h, "Spindle (rpm)").as_deref(), Some("12223"));
    assert_eq!(value(&f.h, "Cut feed (mm/min)").as_deref(), Some("1862"));
    assert_eq!(value(&f.h, "Plunge feed (mm/min)").as_deref(), Some("582"));
    assert_eq!(value(&f.h, "Step down (mm)").as_deref(), Some("1.587"));
    assert_eq!(value(&f.h, "Stepover (× Ø)").as_deref(), Some("0.4"));
    assert!(
        f.h.get_all_by_label_contains(
            "from flat6.35's preset for aluminium (demo values: check against your tool \
             maker's figures)"
        )
        .count()
            >= 5
    );
    Script::new(&mut f.h).type_into("Operation name", "demo-pocket");
    Script::new(&mut f.h).type_into("Bottom (mm)", "-2");
    f.click("Add the operation");
    let op = &f.job()["setups"][0]["operations"][1];
    assert_eq!(op["id"], "demo-pocket", "{:?}", f.h.state().problem_lines());
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 12223.0, "cut": 1862.0, "plunge": 582.0 })
    );
}

/// A library file that is not one (not text, too large, not JSON, another schema, a bad tool)
/// is a start-up notice naming it and the library starts empty; nothing panics. The first save
/// goes to a file of its own, and the unreadable file stays as it is.
#[test]
fn unreadable_libraries_are_notices() {
    let big = vec![b' '; MAX_LIBRARY_BYTES + 1];
    let bad_tool = br#"{"schema": "pathcraft.tools/1", "tools": [{"id": "x", "tool": {}}]}"#;
    let cases: [(&[u8], &str); 6] = [
        (&[0xff, 0xfe, 0x00], "it is not UTF-8 text"),
        (&big, "limited to"),
        (b"{ not json", "parse"),
        (b"", "parse"),
        (
            br#"{"schema": "pathcraft.recent/1", "files": []}"#,
            "schema_version",
        ),
        (bad_tool, "parse"),
    ];
    for (bytes, why) in cases {
        let mut f = Fixture::new(Some(bytes));
        assert_eq!(f.lib().origin, Origin::Unreadable, "{why}");
        assert!(f.lib().tools.is_empty());
        assert!(f.h.state().libraries().is_empty());
        let notice = f.h.state().notices().join("\n");
        assert!(notice.contains(LIBRARY_NAME), "{notice}");
        assert!(notice.contains("left as it is and not used"), "{notice}");
        assert!(notice.contains(why), "{why}: {notice}");

        // The first save goes to a new file; the unreadable one is not touched.
        f.open_job();
        f.window();
        f.h.get_by_label_contains("The stored library could not be read");
        f.close();
        f.click("Tool flat6");
        f.click("Save to library");
        let store = f.settings.store.borrow().clone();
        assert_eq!(
            store.get(LIBRARY_NAME).map(Vec::as_slice),
            Some(bytes),
            "{why}"
        );
        let stored: Value = serde_json::from_slice(
            store
                .get("tool-libraries/my-tools-2.json")
                .unwrap_or_else(|| panic!("{why}: {:?}", store.keys())),
        )
        .unwrap();
        assert_eq!(stored["name"], "My tools");
        assert_eq!(stored["tools"][0]["id"], "flat6");
        assert_eq!(f.lib().origin, Origin::Stored);
    }
}

/// A store that cannot be written is an error of the action; the library stays as it was.
#[test]
fn a_failing_store_keeps_the_library() {
    let mut f = Fixture::new(None);
    f.open_job();
    *f.settings.fail.borrow_mut() = Some("disk full".into());
    f.click("Tool flat6");
    f.click("Save to library");
    assert!(f.codes().contains(&code::LIBRARY_NOT_SAVED.to_owned()));
    assert!(f.h.state().problem_lines().join("\n").contains("disk full"));
    assert_eq!(f.lib().origin, Origin::Demo);
    assert!(f.lib().tool("flat6").is_none());
}

// ---------------------------------------------------------------------------------------------
// The functions the window and the job tree call.

#[test]
fn copies_get_free_ids_and_numbers() {
    let tool = json!({ "id": "t", "tool": { "number": 1 }, "demo": true, "notes": "n",
                       "presets": [] });
    let job = json!({ "tools": [] });
    assert_eq!(
        entry_for_job(&job, "Shop", &tool),
        json!({ "id": "t", "tool": { "number": 1 }, "library": "Shop" })
    );
    let job = json!({ "tools": [
        { "id": "t", "tool": { "number": 1 } },
        { "id": "t-2", "tool": { "number": 4 } }
    ] });
    assert_eq!(
        entry_for_job(&job, "Shop", &tool),
        json!({ "id": "t-3", "tool": { "number": 5 }, "library": "Shop", "library_id": "t" })
    );
    // A long id stays within the format's 64 characters.
    let long = json!({ "id": "x".repeat(64), "tool": { "number": 1 } });
    let job = json!({ "tools": [{ "id": "x".repeat(64), "tool": { "number": 1 } }] });
    let id = entry_for_job(&job, "Shop", &long)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(id.len() <= 64 && id.ends_with("-2"), "{id}");
    // Nonsense in, no panic out.
    let _ = entry_for_job(&json!(null), "Shop", &json!(7));
}

#[test]
fn saving_back_replaces_by_id() {
    let lib = vec![
        json!({ "id": "a", "tool": { "number": 1 }, "notes": "mine" }),
        json!({ "id": "b", "tool": { "number": 2 }, "demo": true, "notes": "demo" }),
    ];
    // Unchanged: nothing to save.
    assert_eq!(
        with_tool_saved(&lib, &json!({ "id": "a", "tool": { "number": 1 } })),
        None
    );
    // Changed: in place, the user's notes kept, a demo tool's dropped with its mark.
    let out = with_tool_saved(&lib, &json!({ "id": "a", "tool": { "number": 9 } })).unwrap();
    assert_eq!(
        out[0],
        json!({ "id": "a", "tool": { "number": 9 }, "notes": "mine" })
    );
    let out = with_tool_saved(&lib, &json!({ "id": "b", "tool": { "number": 9 } })).unwrap();
    assert_eq!(out[1], json!({ "id": "b", "tool": { "number": 9 } }));
    // New: at the end.
    let out = with_tool_saved(&lib, &json!({ "id": "c", "tool": {} })).unwrap();
    assert_eq!(out.len(), 3);

    // A preset (M2d.9): in place of the tool's one for its material, else after its others;
    // nothing for a preset held as it is or a tool not in the library.
    let lib = vec![json!({ "id": "c", "tool": {}, "presets": [
        { "material": "aluminium", "rpm": 1, "demo": true }, { "material": "pcb", "rpm": 2 }
    ] })];
    let al = json!({ "material": "aluminium", "rpm": 3 });
    let out = with_library_preset(&lib, "c", &al).unwrap();
    assert_eq!(
        out[0]["presets"],
        json!([al, { "material": "pcb", "rpm": 2 }])
    );
    assert_eq!(with_library_preset(&out, "c", &al), None);
    assert_eq!(with_library_preset(&lib, "d", &al), None);
    let wood = json!({ "material": "wood", "rpm": 4 });
    let out = with_library_preset(&lib, "c", &wood).unwrap();
    assert_eq!(out[0]["presets"][2], wood);

    // A job tool's preset changed in its editor is the user's: it loses its demo mark.
    let old = lib[0].clone();
    let mut new = old.clone();
    new["presets"][0]["rpm"] = json!(11);
    let new = presets_changed_lose_demo(&old, &new);
    assert!(!is_demo(&new["presets"][0]));
    let same = presets_changed_lose_demo(&old, &old);
    assert!(is_demo(&same["presets"][0]));
}

/// The library flat end mill as the Tool choice offers it (M2b.18).
const FLAT_CHOICE: &str = "flat6.35 (from your tool library, demo)";

impl Fixture {
    /// The undo steps of the open job.
    fn undo_steps(&self) -> usize {
        self.h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
    }

    fn tool_ids(&self) -> Vec<String> {
        self.job()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// A new operation with a tool of the library (M2b.18, the owner on #140): the choice offers
/// it beside the job's, its preset fills the feeds, and *Add the operation* copies the tool
/// into the job and adds the operation in one `job.edit`, one undo step: one Undo removes
/// both.
#[test]
fn a_library_tool_comes_with_its_new_operation_in_one_undo_step() {
    let mut f = Fixture::new(None);
    f.open_job();
    assert_eq!(f.tool_ids(), ["flat6"]);
    let steps = f.undo_steps();
    f.click("Toolpaths");
    f.click("Add pocket");
    Script::new(&mut f.h).choose("Tool", FLAT_CHOICE);
    // The library tool's preset for aluminium, by the tool's name.
    let value = |h: &Harness<'_, Shell>, label: &str| h.get_by_label(label).value();
    assert_eq!(value(&f.h, "Spindle (rpm)").as_deref(), Some("12223"));
    assert!(
        f.h.get_all_by_label_contains("from library tool flat6.35's preset for aluminium")
            .count()
            >= 3
    );
    Script::new(&mut f.h).type_into("Operation name", "lib-pocket");
    Script::new(&mut f.h).type_into("Bottom (mm)", "-2");
    let n = f.ran().len();
    f.click("Add the operation");
    assert_eq!(
        f.ran()[n..],
        ["job.validate", "job.edit"],
        "{:?}",
        f.h.state().problem_lines()
    );
    assert_eq!(f.tool_ids(), ["flat6", "flat6.35"]);
    let job = f.job();
    let op = &job["setups"][0]["operations"][1];
    assert_eq!(
        (&op["id"], &op["tool"]),
        (&json!("lib-pocket"), &json!("flat6.35"))
    );
    // The copy is the library's, as Add to job makes it.
    let lib = f.lib().tool("flat6.35").unwrap().clone();
    assert_eq!(
        job["tools"][1],
        entry_for_job(&json!({ "tools": [job["tools"][0]] }), "My tools", &lib)
    );
    assert_eq!(
        f.h.state().selection(),
        &crate::workspace::Selection::Op("lib-pocket".into())
    );
    assert_eq!(f.undo_steps(), steps + 1);
    assert_eq!(
        f.h.state()
            .ws
            .job
            .as_ref()
            .unwrap()
            .undo
            .first()
            .map(String::as_str),
        Some("add lib-pocket, with tool flat6.35 from the tool library")
    );
    let v = f.h.state_mut().call("job.validate", json!({ "job": job }));
    assert!(v.is_ok(), "{v:?}");

    f.click("Job");
    f.click("Undo");
    assert_eq!(f.tool_ids(), ["flat6"]);
    let ops = f.job()["setups"][0]["operations"].as_array().unwrap().len();
    assert_eq!(ops, 1);
    assert_eq!(f.undo_steps(), steps);
}

/// An operation changed to a tool of the library whose id the job uses for another tool:
/// the choice says the copy's id, the job's tool stays as it is (never overwritten, golden
/// rule 2), and the copy and the change are one undo step.
#[test]
fn a_library_tool_whose_id_the_job_uses_is_copied_under_a_free_id() {
    let mut f = Fixture::new(None);
    f.open_job();
    f.window();
    f.click(FLAT);
    f.click("Add to job");
    f.close();
    // The job's flat6.35, detached and changed in the job: no longer the library's.
    let mine = json!("my own 1/4 in end mill");
    f.h.state_mut()
        .call(
            "job.edit",
            json!({ "patch": [
                { "op": "remove", "path": "/tools/1/library" },
                { "op": "replace", "path": "/tools/1/tool/name", "value": mine }
            ] }),
        )
        .unwrap();
    f.h.state_mut().refresh();
    f.h.run();
    let steps = f.undo_steps();
    f.click("Operation pocket");
    Script::new(&mut f.h).choose(
        "Tool",
        "flat6.35 (from your tool library, demo, added as flat6.35-2)",
    );
    f.click("Apply operation");
    assert_eq!(f.tool_ids(), ["flat6", "flat6.35", "flat6.35-2"]);
    let job = f.job();
    assert_eq!(job["tools"][1]["tool"]["name"], mine);
    assert_eq!(job["tools"][2]["tool"]["number"], 3);
    assert_eq!(job["setups"][0]["operations"][0]["tool"], "flat6.35-2");
    assert_eq!(f.undo_steps(), steps + 1);
    assert_eq!(
        f.h.state()
            .ws
            .job
            .as_ref()
            .unwrap()
            .undo
            .first()
            .map(String::as_str),
        Some("change pocket, with tool flat6.35 from the tool library as flat6.35-2")
    );
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.tool_ids(), ["flat6", "flat6.35"]);
    assert_eq!(f.job()["setups"][0]["operations"][0]["tool"], "flat6");
}
