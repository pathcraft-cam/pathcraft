//! M2d.8, M2i.7: library tools beside the job's. How a job tool stands to the libraries (from
//! one, not refreshed, its library or library tool missing, the job's own) as a function and
//! on its row of the job tree; the tool library window, opened from the Job tab, the Tools
//! node and the new tool editor, closed by its button and Escape. What follows from a link
//! (the refresh, editing the library tool, detaching) is tested in `library_link/tests.rs`.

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
const JOB: &str = crate::abs!("/w/07/job.json");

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
}

impl Fixture {
    /// The corpus pocket job (aluminium stock, tool flat6 T1) open over a settings store
    /// holding `tools` as the library, or nothing (the demo tools).
    fn new(tools: Option<&[Value]>) -> Fixture {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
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
        Fixture { h }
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
}

fn view(name: &str, tools: Vec<Value>) -> crate::libraries::LibraryView {
    crate::libraries::LibraryView {
        name: name.to_owned(),
        file: None,
        tools,
        lasers: Vec::new(),
        writable: true,
        origin: Origin::Stored,
    }
}

/// From a library: its `library` names a loaded library that has the tool (`library_id`, or
/// its own id) with the same values, the T number aside. Not refreshed: other values there.
/// Otherwise the library or its tool is missing, or the tool is the job's own.
#[test]
fn a_job_tool_stands_to_the_libraries_by_its_link() {
    let preset = |m: &str, rpm: f64| json!({ "material": m, "rpm": rpm, "cut": 1000.0 });
    let mut lib = lib_tool("flat3", None, 3.0);
    lib["presets"] = json!([preset("aluminium", 1.0), preset("wood", 2.0)]);
    lib["notes"] = json!("library only");
    lib["group"] = json!("small");
    let libs = [view(
        "Shop",
        vec![lib.clone(), lib_tool("flat6", Some(4), 6.0)],
    )];
    let shop = || "Shop".to_owned();

    // A tool with the library tool's id and values but no `library` is the job's own.
    let mut own = lib_tool("flat3", Some(7), 3.0);
    own["presets"] = lib["presets"].clone();
    assert_eq!(link_status(&libs, &own), Link::NotInLibrary);
    let mut entry = own.clone();
    entry["library"] = json!("Shop");
    assert_eq!(link_status(&libs, &entry), Link::From { library: shop() });
    let mut other = entry.clone();
    other["tool"]["flutes"] = json!(3);
    assert_eq!(
        link_status(&libs, &other),
        Link::NotRefreshed { library: shop() }
    );
    let mut other = entry.clone();
    other["presets"][1]["rpm"] = json!(5.0);
    assert_eq!(
        link_status(&libs, &other),
        Link::NotRefreshed { library: shop() }
    );
    // A renamed copy is linked by its `library_id`.
    let mut renamed = entry.clone();
    renamed["id"] = json!("flat3-2");
    assert_eq!(
        link_status(&libs, &renamed),
        Link::ToolMissing {
            library: shop(),
            library_id: "flat3-2".into()
        }
    );
    renamed["library_id"] = json!("flat3");
    assert_eq!(link_status(&libs, &renamed), Link::From { library: shop() });
    assert_eq!(
        job_copy(&json!({ "tools": [renamed.clone()] }), "Shop", "flat3"),
        Some(&renamed)
    );
    assert_eq!(
        job_copy(&json!({ "tools": [own.clone()] }), "Shop", "flat3"),
        None
    );
    assert_eq!(
        link_status(&[], &entry),
        Link::LibraryMissing { library: shop() }
    );

    // A refresh: the library's values under the job's id, number and link.
    let mut changed = renamed.clone();
    changed["tool"]["flutes"] = json!(3);
    let fresh = refreshed_entry(&changed, &lib);
    assert_eq!(fresh, renamed);
    assert!(fresh.get("demo").is_none() && fresh.get("notes").is_none());
    // The library tool as the job's edit leaves it: the job's values under the library's own
    // id, number (none here), notes and group; no demo mark.
    let up = library_tool_from(&changed, &lib);
    assert_eq!(up["id"], "flat3");
    assert!(up["tool"].get("number").is_none());
    assert_eq!(up["tool"]["flutes"], 3);
    assert_eq!(
        (&up["notes"], &up["group"]),
        (&json!("library only"), &json!("small"))
    );
    assert!(up.get("demo").is_none() && up.get("library").is_none());
    assert_eq!(
        library_tool_from(&changed, &libs[0].tools[1])["tool"]["number"],
        4
    );

    // A copy for a job: linked, and renamed where the job has the id.
    let job = json!({ "tools": [own] });
    let copy = entry_for_job(&job, "Shop", &lib);
    assert_eq!(
        (&copy["id"], &copy["library"], &copy["library_id"]),
        (&json!("flat3-2"), &json!("Shop"), &json!("flat3"))
    );
    let copy = entry_for_job(&json!({ "tools": [] }), "Shop", &lib);
    assert_eq!(copy["id"], "flat3");
    assert!(copy.get("library_id").is_none());

    // The words and what they mean.
    let all = [
        Link::From { library: shop() },
        Link::NotRefreshed { library: shop() },
        Link::LibraryMissing { library: shop() },
        Link::ToolMissing {
            library: shop(),
            library_id: "flat3".into(),
        },
        Link::NotInLibrary,
    ];
    let words: Vec<String> = all.iter().map(Link::text).collect();
    assert_eq!(
        words,
        [
            "from Shop",
            "not refreshed",
            "library Shop missing",
            "not in Shop any more",
            "not in a library"
        ]
    );
    for l in &all {
        assert!(
            l.meaning("flat3").contains("flat3") || *l == all[0],
            "{l:?}"
        );
        assert_eq!(
            l.at_hand(),
            matches!(l, Link::From { .. } | Link::NotRefreshed { .. })
        );
    }
}

/// The library is no node of the tree; each job tool's row carries its status, as its
/// accessibility text and in its tooltip: the corpus job's flat6 (the job's own), the demo
/// flat6.35 copied in (from My tools) and the demo flat3 copied in and changed behind the
/// library's back (not refreshed). The inspector offers what the status allows.
#[test]
fn the_tree_marks_where_each_tool_comes_from() {
    let mut f = Fixture::new(None);
    assert!(
        f.h.state()
            .tree_rows()
            .iter()
            .all(|r| !r.label.starts_with(TOOL_ROW))
    );
    f.add(&["flat6.35", "flat3"]);
    assert_eq!(f.job_tool("flat3")["library"], "My tools");
    assert_eq!(f.job()["libraries"], json!(["My tools"]));
    f.change("flat3", "name", json!("my 3 mm end mill"));
    let my = || "My tools".to_owned();
    let row = |f: &Fixture, l: &str| f.h.state().tree_row(l).unwrap();
    // The tools stand under the library each is from, then those in none (M2i.8); a row
    // says only what is not as its group says.
    let texts: Vec<String> =
        f.h.state()
            .tree_rows()
            .iter()
            .skip_while(|r| r.label != crate::job_tree::TOOLS)
            .skip(1)
            .take(5)
            .map(crate::job_tree::Row::text)
            .collect();
    assert_eq!(
        texts,
        [
            "My tools, 2 tools",
            "T2 flat6.35, 6.35 mm (1/4 in) flat end mill, 2 flutes (demo)",
            "T3 flat3, my 3 mm end mill, not refreshed",
            "Not in a library, 1 tool",
            "T1 flat6, 6 mm flat",
        ],
    );
    for (label, link, shown) in [
        ("Tool flat6", Link::NotInLibrary, false),
        ("Tool flat6.35", Link::From { library: my() }, false),
        ("Tool flat3", Link::NotRefreshed { library: my() }, true),
    ] {
        let r = row(&f, label);
        let status = r.status.as_ref().map(|s| s.text.clone());
        assert_eq!(status, shown.then(|| link.text()), "{label}");
        if shown {
            let value = f.h.get_by_label(label).value().unwrap_or_default();
            assert!(value.ends_with(&link.text()), "{value}");
            assert_eq!(r.status.map(|s| s.icon), Some(link.icon()));
        }
        let id = label.trim_start_matches("Tool ");
        assert_eq!(r.tooltip, Some(link.meaning(id)));
        assert_eq!(f.h.state().tool_link(id), Some(link));
    }
    // Each tool's inspector says it too, with the buttons its status offers.
    f.click("Tool flat6.35");
    f.h.get_by_label(&Link::From { library: my() }.meaning("flat6.35"));
    f.h.get_by_label(DETACH);
    assert!(f.h.query_by_label("Save to library").is_none());
    f.click("Tool flat6");
    f.h.get_by_label("Save to library");
    assert!(f.h.query_by_label(DETACH).is_none());
    // The buttons of the copies with a status are gone (M2i.7).
    for gone in ["Update library tool", "Reset from library"] {
        assert!(crate::actions::tooltip(gone).is_none(), "{gone}");
    }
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
    f.h.get_by_label("In this job as T2 flat3: from My tools");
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
