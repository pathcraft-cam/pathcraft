//! M2d.8: library tools beside the job's. The link status of a job tool (linked, changed, not
//! in the library) as a function and on its row of the job tree; the tool library window,
//! opened from the Job tab, the Tools node and the new tool editor, closed by its button and
//! Escape; *Reset from library* as one undoable `job.edit`; *Update library tool* only after
//! its prompt, keeping the library tool's own T number.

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
use crate::workspace::Selection;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = "/w/07/job.json";

/// A library tool as `tools.load` hands it out.
fn lib_tool(id: &str, number: Option<u64>, d: f64) -> Value {
    let mut tool = json!({
        "name": format!("{d} mm flat"), "cutter": { "kind": "flat", "d": d },
        "flute_length": 12.0, "shank_d": d, "stickout": 20.0, "gauge_length": 60.0,
        "flutes": 2, "center_cutting": true
    });
    if let Some(n) = number {
        tool["number"] = json!(n);
    }
    json!({ "id": id, "tool": tool })
}

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
}

impl Fixture {
    /// The corpus pocket job (aluminium stock, tool flat6 T1) open over a settings store
    /// holding `tools` as the library, or nothing (the demo tools).
    fn new(tools: Option<&[Value]>) -> Fixture {
        let files = SharedHost::with(&[(JOB, POCKET_JOB), ("/w/07/part.dxf", POCKET_DXF)]);
        let settings = MemSettings::over(&files);
        if let Some(t) = tools {
            let text = json!({ "schema": TOOLS_SCHEMA, "tools": t }).to_string();
            settings
                .store
                .borrow_mut()
                .insert(LIBRARY_NAME.into(), text.into_bytes());
        }
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        let r = h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        h.state_mut().refresh();
        h.run();
        Fixture { h, settings }
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    /// Copies the library tools `ids` into the job from the window, opened from the Job tab
    /// and closed again.
    fn add(&mut self, ids: &[&str]) {
        self.click("Job");
        self.click(OPEN);
        for id in ids {
            self.click(&format!("{TOOL_ROW}{id}"));
            self.click("Add to job");
        }
        self.click(CLOSE);
    }

    fn job(&self) -> Value {
        self.h.state().job().cloned().unwrap_or_default()
    }

    fn job_tool(&self, id: &str) -> Value {
        self.job()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
            .unwrap()
    }

    /// A field of the job tool `id` replaced, as the editor would apply it.
    fn change(&mut self, id: &str, field: &str, value: Value) {
        let i = self
            .h
            .state()
            .ws
            .job
            .as_ref()
            .unwrap()
            .position("tools", id);
        let path = format!("/tools/{}/tool/{field}", i.unwrap());
        self.h
            .state_mut()
            .call(
                "job.edit",
                json!({ "patch": [{ "op": "replace", "path": path, "value": value }] }),
            )
            .unwrap();
        self.h.state_mut().refresh();
        self.h.run();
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

    fn stored(&self) -> Option<Value> {
        let b = self.settings.store.borrow().get(LIBRARY_NAME).cloned()?;
        serde_json::from_slice(&b).ok()
    }

    fn undo_steps(&self) -> usize {
        self.h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
    }
}

/// Linked: the same id and values, the T number, the presets' order and their demo marks
/// aside; changed: the same id, another value (of the tool or a preset); not in the library:
/// no tool with its id. Reset and update keep the job's and the library's numbers.
#[test]
fn a_job_tool_is_linked_changed_or_not_in_the_library() {
    let preset = |m: &str, rpm: f64| json!({ "material": m, "rpm": rpm, "cut": 1000.0 });
    let mut lib = lib_tool("flat3", None, 3.0);
    lib["presets"] = json!([preset("aluminium", 1.0), preset("wood", 2.0)]);
    lib["presets"][0]["demo"] = json!(true);
    lib["demo"] = json!(true);
    lib["notes"] = json!("library only");
    let tools = [lib.clone(), lib_tool("flat6", Some(4), 6.0)];
    let mut entry = lib_tool("flat3", Some(7), 3.0);
    entry["presets"] = json!([preset("wood", 2.0), preset("aluminium", 1.0)]);
    assert_eq!(link_status(&tools, &entry), Link::Linked);
    let mut other = entry.clone();
    other["tool"]["flutes"] = json!(3);
    assert_eq!(link_status(&tools, &other), Link::Changed);
    let mut other = entry.clone();
    other["presets"][1]["rpm"] = json!(5.0);
    assert_eq!(link_status(&tools, &other), Link::Changed);
    let mut other = entry.clone();
    other["id"] = json!("flat3-2");
    assert_eq!(link_status(&tools, &other), Link::NotInLibrary);
    assert_eq!(link_status(&[], &entry), Link::NotInLibrary);

    // Reset: the library's values under the job's id and number.
    let mut changed = entry.clone();
    changed["tool"]["flutes"] = json!(3);
    let reset = reset_entry(&changed, &lib);
    assert_eq!(reset["tool"]["number"], 7);
    assert_eq!(reset["tool"]["flutes"], 2);
    assert_eq!(reset["presets"], lib["presets"]);
    assert!(reset.get("demo").is_none() && reset.get("notes").is_none());
    assert_eq!(link_status(&tools, &reset), Link::Linked);
    // Update: the job's values under the library's number, or none.
    let up = update_entry(&changed, &lib);
    assert!(up["tool"].get("number").is_none());
    assert_eq!(up["tool"]["flutes"], 3);
    let up = update_entry(&changed, &tools[1]);
    assert_eq!(up["tool"]["number"], 4);

    // The words and the icons, one each.
    let all = [Link::Linked, Link::Changed, Link::NotInLibrary];
    let words: Vec<&str> = all.iter().map(|l| l.text()).collect();
    assert_eq!(words, ["linked", "changed", "not in the library"]);
    let icons: std::collections::BTreeSet<String> =
        all.iter().map(|l| format!("{:?}", l.icon())).collect();
    assert_eq!(icons.len(), 3);
    for l in all {
        assert!(l.meaning("flat3").contains("flat3"), "{l:?}");
    }
}

/// The library is no node of the tree; each job tool's row carries its status, as its
/// accessibility text and in its tooltip: the corpus job's flat6 (not in the demo library),
/// the demo flat6.35 copied in (linked) and the demo flat3 copied in and changed in the job.
#[test]
fn the_tree_marks_linked_changed_and_unlinked_tools() {
    let mut f = Fixture::new(None);
    assert!(
        f.h.state()
            .tree_rows()
            .iter()
            .all(|r| !r.label.starts_with(TOOL_ROW))
    );
    f.add(&["flat6.35", "flat3"]);
    f.change("flat3", "name", json!("my 3 mm end mill"));
    let row = |f: &Fixture, l: &str| f.h.state().tree_row(l).unwrap();
    let status = |f: &Fixture, l: &str| row(f, l).status.map(|s| s.text);
    assert_eq!(
        status(&f, "Tool flat6").as_deref(),
        Some("not in the library")
    );
    assert_eq!(status(&f, "Tool flat6.35").as_deref(), Some("linked"));
    assert_eq!(status(&f, "Tool flat3").as_deref(), Some("changed"));
    // The status is the row's accessibility text, and its tooltip says what it means.
    for (label, link) in [
        ("Tool flat6", Link::NotInLibrary),
        ("Tool flat6.35", Link::Linked),
        ("Tool flat3", Link::Changed),
    ] {
        let r = row(&f, label);
        let value = f.h.get_by_label(label).value().unwrap_or_default();
        assert!(value.ends_with(link.text()), "{value}");
        let id = label.trim_start_matches("Tool ");
        assert_eq!(r.tooltip, Some(link.meaning(id)));
        assert_eq!(r.status.map(|s| s.icon), Some(link.icon()));
    }
    // Each tool's inspector says it too, with the buttons its status offers.
    f.click("Tool flat6.35");
    f.h.get_by_label(&Link::Linked.meaning("flat6.35"));
    for b in [UPDATE, RESET, "Save to library"] {
        assert!(f.h.query_by_label(b).is_none(), "{b}");
    }
    f.click("Tool flat3");
    f.h.get_by_label(&Link::Changed.meaning("flat3"));
    f.h.get_by_label(UPDATE);
    f.h.get_by_label(RESET);
    assert!(f.h.query_by_label("Save to library").is_none());
    f.click("Tool flat6");
    f.h.get_by_label("Save to library");
    assert!(f.h.query_by_label(UPDATE).is_none());
}

/// *Reset from library*: the changed job tool takes the library's values, keeping its id and
/// T number, in one `job.edit`; Undo takes it back.
#[test]
fn reset_from_library_is_one_undoable_edit() {
    let mut f = Fixture::new(None);
    f.add(&["flat3"]);
    let copied = f.job_tool("flat3");
    f.change("flat3", "flutes", json!(4));
    f.change("flat3", "name", json!("mine"));
    let changed = f.job_tool("flat3");
    f.click("Tool flat3");
    let steps = f.undo_steps();
    let n = f.ran().len();
    f.click(RESET);
    assert_eq!(f.ran()[n..], ["job.edit"]);
    assert_eq!(f.job_tool("flat3"), copied);
    assert_eq!(f.h.state().tool_link("flat3"), Some(Link::Linked));
    assert_eq!(f.undo_steps(), steps + 1);
    assert_eq!(f.h.state().selection(), &Selection::Tool("flat3".into()));
    // The editor shows the values reset.
    assert_eq!(
        f.h.get_by_label("Tool description").value().as_deref(),
        copied["tool"]["name"].as_str()
    );
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.job_tool("flat3"), changed);
    assert_eq!(f.h.state().tool_link("flat3"), Some(Link::Changed));
    // Nothing stored: the library is not the job's.
    assert!(f.stored().is_none());
}

/// *Update library tool* asks first and runs nothing; *Cancel update* saves nothing; *Update
/// the library tool* saves the job tool's values over the library tool's (`tools.check`),
/// which keeps its own T number (none here) and notes. The job is not changed.
#[test]
fn update_library_tool_asks_first() {
    let mut mine = lib_tool("flat3", None, 3.0);
    mine["notes"] = json!("from the drawer");
    let mut f = Fixture::new(Some(&[mine]));
    f.add(&["flat3"]);
    assert_eq!(f.job_tool("flat3")["tool"]["number"], 2);
    f.change("flat3", "flutes", json!(4));
    f.click("Tool flat3");
    let before = f.stored();
    let steps = f.undo_steps();
    let n = f.ran().len();
    f.click(UPDATE);
    assert_eq!(f.ran().len(), n);
    f.h.get_by_label("Update library tool flat3?");
    f.h.get_by_label_contains("Undo does not take this back");
    f.click(CANCEL_UPDATE);
    assert_eq!(f.ran().len(), n);
    assert!(f.h.query_by_label(CONFIRM_UPDATE).is_none());
    assert_eq!(f.stored(), before);

    f.click(UPDATE);
    f.click(CONFIRM_UPDATE);
    assert_eq!(f.ran()[n..], ["tools.check"]);
    let lib = f.h.state().tool_library().tool("flat3").unwrap().clone();
    assert_eq!(lib["tool"]["flutes"], 4);
    assert!(lib["tool"].get("number").is_none());
    assert_eq!(lib["notes"], "from the drawer");
    assert_eq!(f.stored().unwrap()["tools"][0], lib);
    assert_eq!(f.h.state().tool_link("flat3"), Some(Link::Linked));
    assert_eq!(f.undo_steps(), steps);
    assert_eq!(f.job_tool("flat3")["tool"]["number"], 2);
}

/// The window opens from the Job tab, the Tools node and the new tool editor (each running
/// nothing) and closes with its button and with Escape; it shows its first tool, then the one
/// clicked, and whether the job holds it. Without a job it opens too, Add to job disabled.
#[test]
fn the_window_opens_from_three_places_and_closes() {
    let mut f = Fixture::new(None);
    let n = f.ran().len();
    let first = f.h.state().tool_library().tools[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    f.click("Job");
    f.click(OPEN);
    assert_eq!(f.h.state().library_window_tool(), Some(first.as_str()));
    f.h.get_by_label(&format!("{SHOWN}{first}"));
    f.click(&format!("{TOOL_ROW}flat6.35"));
    assert_eq!(f.h.state().library_window_tool(), Some("flat6.35"));
    f.h.get_by_label("Not in this job.");
    f.click(CLOSE);
    assert!(!f.h.state().library_window_open());

    f.click("Job");
    f.click(OPEN);
    assert!(f.h.state().library_window_open());
    // Not modal (M2i.5): Escape does not close it, and the shell behind it takes clicks.
    f.h.key_press(egui::Key::Escape);
    f.h.run();
    assert!(f.h.state().library_window_open());
    f.click("Toolpaths");
    assert!(f.h.state().library_window_open());
    f.click("Job");
    f.click(CLOSE);
    assert!(!f.h.state().library_window_open());

    f.click("Add tool");
    f.click(FROM_LIBRARY);
    assert!(f.h.state().library_window_open());
    f.click(&format!("{TOOL_ROW}flat3"));
    f.click("Add to job");
    // The copy is selected behind the window, which stays open.
    assert!(f.h.state().library_window_open());
    assert_eq!(f.h.state().selection(), &Selection::Tool("flat3".into()));
    f.h.get_by_label("In this job as T2 flat3: linked");
    f.click(CLOSE);
    assert_eq!(f.ran()[n..], ["job.edit"]);

    // No job: the window opens; Add to job says why it is disabled.
    let files = SharedHost::with(&[]);
    let engine = EngineDispatch::over(Box::new(files), library());
    let mut h = harness_sized(Shell::new(Box::new(engine)), TALL);
    h.run();
    Script::new(&mut h).click(OPEN);
    assert!(h.get_by_label("Add to job").accesskit_node().is_disabled());
    h.get_by_label("No job open: open or start one to add the tool to it.");
}
