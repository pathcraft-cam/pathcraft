//! M2i.7: the library as the one source of a job's tools, through the shell. A job with a
//! tool from a library is refreshed when it is opened and when the library changes (a message
//! per tool and value, one undo step, the job changed and its file untouched); a missing
//! library leaves the copies with a message; *Apply tool* on a linked tool changes the
//! library tool and the job together or neither; *Detach from library*; *Add to job* and
//! *Save to library* make links.

use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::tool_library::DETACH;
use crate::tool_library::Link;
use pathcraft_engine::Host;
use serde_json::Value;
use serde_json::json;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");
const SHOP: &str = "tool-libraries/shop.json";

/// The corpus pocket job's `flat6` (T1) as the library "Shop" holds it, with flutes of
/// `flute` mm and a T number of its own.
fn shop_tool(flute: f64) -> Value {
    let job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    let mut tool = job["tools"][0].clone();
    tool["tool"]["flute_length"] = json!(flute);
    tool["tool"]["number"] = json!(9);
    tool["notes"] = json!("from the drawer");
    tool
}

fn shop(tools: Vec<Value>) -> Vec<u8> {
    json!({ "schema": "pathcraft.tools/1", "name": "Shop", "tools": tools })
        .to_string()
        .into_bytes()
}

/// The corpus pocket job with its tool from the library `library`.
fn linked_job(library: &str) -> Vec<u8> {
    let mut job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    job["tools"][0]["library"] = json!(library);
    job["libraries"] = json!([library]);
    serde_json::to_vec_pretty(&job).unwrap()
}

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
    files: SharedHost,
}

impl Fixture {
    /// A shell over the job file `job` and a settings store holding `library` as the
    /// library "Shop"; no job is open yet.
    fn new(job: &[u8], library: Option<Vec<u8>>) -> Fixture {
        let files = SharedHost::with(&[(JOB, job), (crate::abs!("/w/07/part.dxf"), POCKET_DXF)]);
        let settings = MemSettings::over(&files);
        if let Some(b) = library {
            settings.store.borrow_mut().insert(SHOP.into(), b);
        } else {
            settings.folders.borrow_mut().push("tool-libraries".into());
        }
        let engine = EngineDispatch::over(Box::new(files.clone()), library_machines());
        let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        Fixture { h, settings, files }
    }

    /// Opens the job as the shell's *Open* does.
    fn open(&mut self) {
        assert!(
            self.h
                .state_mut()
                .open_job("job.open", json!({ "path": JOB, "discard": true }))
        );
        self.h.run();
    }

    fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    fn job(&self) -> Value {
        self.h.state().job().cloned().unwrap_or_default()
    }

    fn tool(&self, id: &str) -> Value {
        self.h.state().job_tool(id).unwrap()
    }

    fn undo_steps(&self) -> usize {
        self.h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
    }

    fn modified(&self) -> bool {
        self.h.state().ws.job.as_ref().is_some_and(|j| j.modified)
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

    /// The current messages as `code: text`.
    fn messages(&self) -> Vec<String> {
        self.h
            .state()
            .messages()
            .current()
            .iter()
            .map(|m| format!("{}: {}", m.code, m.text))
            .collect()
    }

    fn stored_shop(&self) -> Value {
        let b = self.settings.store.borrow().get(SHOP).cloned().unwrap();
        serde_json::from_slice(&b).unwrap()
    }

    fn from_shop() -> Link {
        Link::From {
            library: "Shop".to_owned(),
        }
    }
}

fn library_machines() -> std::collections::BTreeMap<String, pathcraft_job::Machine> {
    library()
}

/// Opening a job whose library tool changed: each value is a message naming the tool and
/// both numbers, one more sums them up; one undo step; the job is changed and its file is
/// not written. Undo takes the refresh back, and nothing refreshes again by itself.
#[test]
fn opening_a_job_refreshes_its_tools_from_their_library() {
    let job = linked_job("Shop");
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(25.0)])));
    f.open();
    assert_eq!(f.ran().last().map(String::as_str), Some("tools.sync"));
    let tool = f.tool("flat6");
    assert_eq!(tool["tool"]["flute_length"], 25.0);
    // The T number is the job's own; the link stays; the library's notes stay in the library.
    assert_eq!(tool["tool"]["number"], 1);
    assert_eq!(tool["library"], "Shop");
    assert!(tool.get("notes").is_none());
    let messages = f.messages();
    assert!(
        messages.contains(
            &"tool_synced: tool `flat6` from library `Shop`: flute_length 20.0 → 25.0".to_owned()
        ),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.starts_with(
            "tools_refreshed: 1 value(s) of 1 tool(s) were refreshed from their tool libraries"
        )),
        "{messages:?}"
    );
    assert_eq!(f.undo_steps(), 1);
    assert!(f.modified());
    assert_eq!(f.files.read(JOB).unwrap(), job);
    assert_eq!(f.h.state().tool_link("flat6"), Some(Fixture::from_shop()));

    // Undo: the job's copy as its file has it, shown as not refreshed; nothing runs again.
    let n = f.ran().len();
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 20.0);
    assert_eq!(
        f.h.state().tool_link("flat6"),
        Some(Link::NotRefreshed {
            library: "Shop".to_owned()
        })
    );
    assert_eq!(f.ran()[n..], ["job.undo"]);
    assert!(!f.modified());
}

/// Nothing differs: the open is silent, no undo step, the job not changed. A job without a
/// tool from a library does not ask the engine at all.
#[test]
fn a_job_in_step_with_its_library_opens_silently() {
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    assert_eq!(f.ran().last().map(String::as_str), Some("tools.sync"));
    assert!(f.messages().is_empty(), "{:?}", f.messages());
    assert_eq!((f.undo_steps(), f.modified()), (0, false));

    let mut f = Fixture::new(POCKET_JOB, Some(shop(vec![shop_tool(25.0)])));
    f.open();
    assert!(!f.ran().contains(&"tools.sync".to_owned()));
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 20.0);
    assert_eq!(f.h.state().tool_link("flat6"), Some(Link::NotInLibrary));
}

/// A library that is not on this computer, and one that lost the tool: a message each, the
/// job on its copies, unchanged; the tool is edited as the job's own.
#[test]
fn a_missing_library_leaves_the_job_on_its_copies_with_a_message() {
    let mut f = Fixture::new(&linked_job("Elsewhere"), Some(shop(vec![shop_tool(25.0)])));
    f.open();
    let messages = f.messages();
    assert_eq!(
        messages,
        [
            "library_missing: the tool library `Elsewhere` is not at hand: tool `flat6` keep(s) \
          the job's copy"
        ]
    );
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 20.0);
    assert_eq!((f.undo_steps(), f.modified()), (0, false));
    let missing = Link::LibraryMissing {
        library: "Elsewhere".to_owned(),
    };
    assert_eq!(f.h.state().tool_link("flat6"), Some(missing.clone()));
    f.click("Tool flat6");
    f.h.get_by_label(&missing.meaning("flat6"));
    // An edit is the job's alone: no library is checked or written.
    Script::new(&mut f.h).type_into("Tool description", "mine");
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(f.ran()[n..], ["job.validate", "job.edit"]);
    assert_eq!(f.stored_shop()["tools"][0]["tool"]["flute_length"], 25.0);

    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![])));
    f.open();
    assert_eq!(
        f.messages(),
        [
            "library_tool_missing: the tool library `Shop` has no tool `flat6`: tool `flat6` \
          keeps the job's copy"
        ]
    );
    assert_eq!(
        f.h.state().tool_link("flat6"),
        Some(Link::ToolMissing {
            library: "Shop".to_owned(),
            library_id: "flat6".to_owned()
        })
    );
}

/// A library changed while the job is open (a store through the shell, or a reload after a
/// change outside it) refreshes the job, as one undo step each.
#[test]
fn a_library_change_refreshes_the_open_job() {
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    assert_eq!(f.undo_steps(), 0);
    assert!(
        f.h.state_mut()
            .store_library_tools("Shop", vec![shop_tool(22.0)], "changed".into())
    );
    f.h.run();
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 22.0);
    assert_eq!(f.undo_steps(), 1);
    assert!(f.modified());
    assert!(
        f.messages().contains(
            &"tool_synced: tool `flat6` from library `Shop`: flute_length 20.0 → 22.0".to_owned()
        ),
        "{:?}",
        f.messages()
    );

    f.settings
        .store
        .borrow_mut()
        .insert(SHOP.into(), shop(vec![shop_tool(30.0)]));
    f.h.state_mut().reload_libraries();
    f.h.run();
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 30.0);
    assert_eq!(f.undo_steps(), 2);
}

/// *Apply tool* on a tool from a library: the values go to the library tool, which keeps its
/// own T number and notes, and into the job, as one undo step even when the job's T number
/// changes with them.
#[test]
fn applying_a_linked_tool_changes_the_library_tool_in_one_undo_step() {
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    f.click("Tool flat6");
    f.h.get_by_label(&Fixture::from_shop().meaning("flat6"));
    Script::new(&mut f.h).type_into("Tool description", "the good end mill");
    Script::new(&mut f.h).type_into("Tool number (T)", "5");
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(f.ran()[n..], ["job.validate", "tools.check", "job.edit"]);
    let lib = f.stored_shop()["tools"][0].clone();
    assert_eq!(lib["tool"]["name"], "the good end mill");
    assert_eq!(lib["tool"]["number"], 9);
    assert_eq!(lib["notes"], "from the drawer");
    assert_eq!(lib["id"], "flat6");
    let tool = f.tool("flat6");
    assert_eq!(tool["tool"]["name"], "the good end mill");
    assert_eq!(tool["tool"]["number"], 5);
    assert_eq!(tool["library"], "Shop");
    assert_eq!(f.undo_steps(), 1);
    assert_eq!(f.h.state().tool_link("flat6"), Some(Fixture::from_shop()));

    // Only the job's T number: the library is not written.
    let before = f.settings.store.borrow().get(SHOP).cloned();
    Script::new(&mut f.h).type_into("Tool number (T)", "6");
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(f.ran()[n..], ["job.validate", "job.edit"]);
    assert_eq!(f.settings.store.borrow().get(SHOP).cloned(), before);
    assert_eq!(f.undo_steps(), 2);

    // Undo puts the job's copy back, not the library tool.
    f.click("Job");
    f.click("Undo");
    f.click("Undo");
    assert_eq!(f.tool("flat6")["tool"]["name"], "6 mm flat");
    assert_eq!(
        f.stored_shop()["tools"][0]["tool"]["name"],
        "the good end mill"
    );
    assert_eq!(
        f.h.state().tool_link("flat6"),
        Some(Link::NotRefreshed {
            library: "Shop".to_owned()
        })
    );
}

/// All or nothing: when the job would not be valid with the edit (a T number another tool
/// has), the library is not written; when the library cannot be written, the job is not
/// edited.
#[test]
fn a_failed_apply_changes_neither_the_library_nor_the_job() {
    let mut job: Value = serde_json::from_slice(&linked_job("Shop")).unwrap();
    let mut second = job["tools"][0].clone();
    second["id"] = json!("other");
    second["tool"]["number"] = json!(2);
    second.as_object_mut().unwrap().remove("library");
    job["tools"].as_array_mut().unwrap().push(second);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(20.0)])));
    f.open();
    let library = f.settings.store.borrow().get(SHOP).cloned();
    let before = f.job();

    // A duplicate T number with a changed description.
    f.click("Tool flat6");
    Script::new(&mut f.h).type_into("Tool description", "changed");
    Script::new(&mut f.h).type_into("Tool number (T)", "2");
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(f.ran()[n..], ["job.validate"]);
    assert_eq!(f.settings.store.borrow().get(SHOP).cloned(), library);
    assert_eq!(f.job(), before);
    assert_eq!(f.undo_steps(), 0);

    // The library cannot be written.
    Script::new(&mut f.h).type_into("Tool number (T)", "1");
    *f.settings.fail.borrow_mut() = Some("disk full".into());
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(f.ran()[n..], ["job.validate", "tools.check"]);
    assert_eq!(f.settings.store.borrow().get(SHOP).cloned(), library);
    assert_eq!(f.job(), before);
    assert_eq!(f.undo_steps(), 0);
    assert!(f.messages().join("\n").contains("disk full"));
}

/// A new Name for a tool from a library is the job's: the copy stays linked to the same
/// library tool through its `library_id`, and the library tool keeps its id.
#[test]
fn renaming_a_linked_tool_keeps_its_link() {
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    f.click("Tool flat6");
    Script::new(&mut f.h).type_into("Tool name", "rougher");
    f.click("Apply tool");
    let tool = f.tool("rougher");
    assert_eq!(
        (&tool["library"], &tool["library_id"]),
        (&json!("Shop"), &json!("flat6"))
    );
    assert_eq!(f.stored_shop()["tools"][0]["id"], "flat6");
    assert_eq!(f.h.state().tool_link("rougher"), Some(Fixture::from_shop()));
    assert_eq!(f.job()["setups"][0]["operations"][0]["tool"], "rougher");
    // Back to the library tool's id: the field goes again.
    Script::new(&mut f.h).type_into("Tool name", "flat6");
    f.click("Apply tool");
    assert!(f.tool("flat6").get("library_id").is_none());
}

/// *Detach from library*: one undoable edit; the tool is the job's alone, no longer refreshed
/// and edited without the library.
#[test]
fn detach_makes_a_tool_the_jobs_alone() {
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    f.click("Tool flat6");
    let n = f.ran().len();
    f.click(DETACH);
    assert_eq!(f.ran()[n..], ["job.edit"]);
    assert!(f.tool("flat6").get("library").is_none());
    assert_eq!(f.h.state().tool_link("flat6"), Some(Link::NotInLibrary));
    assert_eq!(f.undo_steps(), 1);
    assert!(f.h.query_by_label(DETACH).is_none());
    // The library changes; the job does not follow.
    assert!(
        f.h.state_mut()
            .store_library_tools("Shop", vec![shop_tool(30.0)], "changed".into())
    );
    f.h.run();
    assert_eq!(f.tool("flat6")["tool"]["flute_length"], 20.0);
    assert_eq!(f.undo_steps(), 1);
    // Undo links it again.
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.tool("flat6")["library"], "Shop");
}

/// *Save to library* stores a tool of the job's own in a library and links it; the job
/// names the library.
#[test]
fn saving_a_tool_to_the_library_links_it() {
    let mut f = Fixture::new(POCKET_JOB, Some(shop(vec![])));
    f.open();
    f.click("Tool flat6");
    let n = f.ran().len();
    f.click("Save to library");
    assert_eq!(f.ran()[n..], ["tools.check", "job.edit"]);
    assert_eq!(f.stored_shop()["tools"][0]["id"], "flat6");
    assert!(f.stored_shop()["tools"][0].get("library").is_none());
    assert_eq!(f.tool("flat6")["library"], "Shop");
    assert_eq!(f.job()["libraries"], json!(["Shop"]));
    assert_eq!(f.h.state().tool_link("flat6"), Some(Fixture::from_shop()));
    assert_eq!(f.undo_steps(), 1);
}

/// *Add to job* copies a library tool with its link; where the job has its id, the copy is
/// renamed and keeps the library tool's id; a library tool the job holds is selected.
#[test]
fn adding_a_library_tool_links_the_copy() {
    let mut other = shop_tool(20.0);
    other["id"] = json!("ball3");
    let mut f = Fixture::new(POCKET_JOB, Some(shop(vec![shop_tool(25.0), other])));
    f.open();
    f.h.state_mut().add_library_tool("Shop", "flat6");
    f.h.state_mut().add_library_tool("Shop", "ball3");
    f.h.run();
    let job = f.job();
    assert_eq!(job["libraries"], json!(["Shop"]));
    let copy = &job["tools"][1];
    assert_eq!(
        (&copy["id"], &copy["library"], &copy["library_id"]),
        (&json!("flat6-2"), &json!("Shop"), &json!("flat6"))
    );
    assert_eq!(job["tools"][2]["id"], "ball3");
    assert!(job["tools"][2].get("library_id").is_none());
    assert_eq!(f.h.state().tool_link("flat6-2"), Some(Fixture::from_shop()));
    assert_eq!(f.undo_steps(), 2);
    // Again: nothing is copied, the copy is selected.
    f.h.state_mut().add_library_tool("Shop", "flat6");
    assert_eq!(f.undo_steps(), 2);
    assert_eq!(
        f.h.state().selection(),
        &crate::workspace::Selection::Tool("flat6-2".into())
    );
    // The job validates with its links.
    let job = f.job();
    let v = f.h.state_mut().call("job.validate", json!({ "job": job }));
    assert!(v.is_ok(), "{v:?}");
}

/// A second library, "Bench", holding a tool of the id Shop has too.
const BENCH: &str = "tool-libraries/bench.json";

fn bench() -> Vec<u8> {
    let mut tool = shop_tool(12.0);
    tool["tool"]["name"] = json!("bench end mill");
    json!({ "schema": "pathcraft.tools/1", "name": "Bench", "tools": [tool] })
        .to_string()
        .into_bytes()
}

/// M2i.8: the job tree's Tools stand under the library each comes from, in the job's order
/// of its libraries, then those in no library; a library that is not on this computer says
/// so; a library the job names without a tool from it has its row too.
#[test]
fn the_tree_lists_the_jobs_tools_by_library() {
    let mut job: Value = serde_json::from_slice(&linked_job("Shop")).unwrap();
    let mut own = job["tools"][0].clone();
    own.as_object_mut().unwrap().remove("library");
    own["id"] = json!("own");
    own["tool"]["number"] = json!(2);
    let mut far = own.clone();
    far["id"] = json!("far");
    far["tool"]["number"] = json!(3);
    far["library"] = json!("Elsewhere");
    job["tools"].as_array_mut().unwrap().extend([own, far]);
    job["libraries"] = json!(["Bench", "Shop"]);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(20.0)])));
    f.settings.store.borrow_mut().insert(BENCH.into(), bench());
    f.h.state_mut().reload_libraries();
    f.open();
    let rows: Vec<String> =
        f.h.state()
            .tree_rows()
            .iter()
            .skip_while(|r| r.label != crate::job_tree::TOOLS)
            .skip(1)
            .take_while(|r| r.label != crate::job_tree::PARTS)
            .map(|r| format!("{} | {}", r.label, r.text()))
            .collect();
    assert_eq!(
        rows,
        [
            "Tool library Bench | Bench, 0 tools",
            "Tool library Shop | Shop, 1 tool",
            "Tool flat6 | T1 flat6, 6 mm flat",
            "Tool library Elsewhere | Elsewhere, 1 tool, not on this computer",
            "Tool far | T3 far, 6 mm flat, library Elsewhere missing",
            "Not in a library | Not in a library, 1 tool",
            "Tool own | T2 own, 6 mm flat",
        ]
    );
}

/// A library's row opens the tool library's window at that library, running nothing.
#[test]
fn a_librarys_row_opens_the_window_at_it() {
    let mut job: Value = serde_json::from_slice(&linked_job("Shop")).unwrap();
    job["libraries"] = json!(["Bench", "Shop"]);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(20.0)])));
    f.settings.store.borrow_mut().insert(BENCH.into(), bench());
    f.h.state_mut().reload_libraries();
    f.open();
    // The window stays on the library it showed (Shop) until a row says otherwise.
    assert_eq!(
        f.h.state().tool_library().tools[0]["tool"]["name"],
        "6 mm flat"
    );
    let n = f.ran().len();
    f.click("Tool library Bench");
    assert!(f.h.state().library_window_open());
    assert_eq!(
        f.h.state().tool_library().tools[0]["tool"]["name"],
        "bench end mill"
    );
    // The window's tree is at the library, with its first tool shown.
    let window = f.h.state().library_window().unwrap();
    assert_eq!(
        window.node,
        crate::tool_library::window::Node::library("Bench")
    );
    assert_eq!(window.shown.as_deref(), Some("flat6"));
    assert_eq!(f.ran().len(), n);
    // The window is not modal: the tree's row moves it to the other library while it is open.
    f.click("Tool library Shop");
    assert!(f.h.state().library_window_open());
    assert_eq!(
        f.h.state().tool_library().tools[0]["tool"]["name"],
        "6 mm flat"
    );
    assert_eq!(
        f.h.state().library_window().unwrap().node,
        crate::tool_library::window::Node::library("Shop")
    );
    // Again on the same row: the window opens each time.
    f.click(crate::tool_library::CLOSE);
    f.click("Tool library Shop");
    assert!(f.h.state().library_window_open());
}

/// An operation's Tool choice offers the tools of the job's libraries, each naming its
/// library; the one chosen is copied with its link, and a library the job did not name yet
/// (the fallback for a job that names none) is named with the copy.
#[test]
fn the_tool_choice_offers_the_jobs_libraries() {
    let mut job: Value = serde_json::from_slice(POCKET_JOB).unwrap();
    job["libraries"] = json!(["Shop", "Bench", "Elsewhere"]);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(25.0)])));
    f.settings.store.borrow_mut().insert(BENCH.into(), bench());
    f.h.state_mut().reload_libraries();
    f.open();
    let offered: Vec<(String, String)> =
        f.h.state()
            .offered_tools()
            .iter()
            .map(|t| {
                (
                    t["library"].as_str().unwrap().to_owned(),
                    t["id"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
    assert_eq!(
        offered,
        [
            ("Shop".to_owned(), "flat6".to_owned()),
            ("Bench".to_owned(), "flat6".to_owned())
        ]
    );
    f.click("Operation pocket");
    let steps = f.undo_steps();
    Script::new(&mut f.h).choose("Tool", "flat6 (from Bench, added as flat6-2)");
    f.click("Apply operation");
    let copy = f.tool("flat6-2");
    assert_eq!(
        (&copy["library"], &copy["library_id"], &copy["tool"]["name"]),
        (&json!("Bench"), &json!("flat6"), &json!("bench end mill"))
    );
    assert_eq!(f.job()["setups"][0]["operations"][0]["tool"], "flat6-2");
    assert_eq!(f.undo_steps(), steps + 1);
    assert_eq!(
        f.h.state().tool_link("flat6-2"),
        Some(Link::From {
            library: "Bench".into()
        })
    );

    // A job that names no library is offered the library the window shows, and names it
    // with the first copy.
    let mut f = Fixture::new(POCKET_JOB, Some(shop(vec![shop_tool(25.0)])));
    f.open();
    assert!(f.job().get("libraries").is_none_or(|l| l == &json!([])));
    f.click("Operation pocket");
    Script::new(&mut f.h).choose("Tool", "flat6 (from your tool library, added as flat6-2)");
    f.click("Apply operation");
    assert_eq!(f.tool("flat6-2")["library"], "Shop");
    assert_eq!(f.job()["libraries"], json!(["Shop"]));
}

/// The job holds two copies of one library tool. *Apply tool* on the one gives the other the
/// same values in the same edit: one undo step, both from the library afterwards.
#[test]
fn applying_one_copy_refreshes_the_other_in_the_same_edit() {
    let mut job: Value = serde_json::from_slice(&linked_job("Shop")).unwrap();
    let mut second = job["tools"][0].clone();
    second["id"] = json!("flat6-2");
    second["library_id"] = json!("flat6");
    second["tool"]["number"] = json!(2);
    job["tools"].as_array_mut().unwrap().push(second);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(20.0)])));
    f.open();
    f.click("Tool flat6");
    Script::new(&mut f.h).type_into("Tool description", "the good end mill");
    let n = f.ran().len();
    f.click("Apply tool");
    assert_eq!(
        f.ran()[n..],
        ["job.validate", "job.validate", "tools.check", "job.edit"]
    );
    assert_eq!(f.undo_steps(), 1);
    for id in ["flat6", "flat6-2"] {
        assert_eq!(f.tool(id)["tool"]["name"], "the good end mill", "{id}");
        assert_eq!(
            f.h.state().tool_link(id),
            Some(Fixture::from_shop()),
            "{id}"
        );
    }
    // The other keeps its own T number and id.
    assert_eq!(f.tool("flat6-2")["tool"]["number"], 2);
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.tool("flat6-2")["tool"]["name"], "6 mm flat");
}

/// Walking the tree with the keys only selects: arrows over the library rows open no window
/// and leave the library the window (and the Tool choice's fallback) shows as it is. Only
/// pressing a library's row (a click, or Enter on the focused row) opens the window.
#[test]
fn walking_the_tree_over_library_rows_opens_nothing() {
    let mut job: Value = serde_json::from_slice(&linked_job("Shop")).unwrap();
    job["libraries"] = json!(["Bench", "Shop"]);
    let job = serde_json::to_vec_pretty(&job).unwrap();
    let mut f = Fixture::new(&job, Some(shop(vec![shop_tool(20.0)])));
    f.settings.store.borrow_mut().insert(BENCH.into(), bench());
    f.h.state_mut().reload_libraries();
    f.open();
    let shown = |f: &Fixture| f.h.state().tool_library().tools[0]["tool"]["name"].clone();
    assert_eq!(shown(&f), "6 mm flat");
    let offered = f.h.state().offered_tools();
    // From the tool's row up over "Tool library Shop" and "Tool library Bench", and down
    // again.
    f.click("Tool flat6");
    let focused = |f: &Fixture| -> String {
        use crate::harness::NodeT;
        use crate::harness::egui_kittest::kittest::by;
        f.h.query_all(by().predicate(|n| n.is_focused()))
            .next()
            .and_then(|n| n.accesskit_node().label())
            .unwrap_or_default()
    };
    let mut tabs = 0;
    while focused(&f) != "Tool flat6" && tabs < 200 {
        f.h.key_press(egui::Key::Tab);
        f.h.run();
        tabs += 1;
    }
    assert_eq!(focused(&f), "Tool flat6");
    let n = f.ran().len();
    for (key, row) in [
        (egui::Key::ArrowUp, "Tool library Shop"),
        (egui::Key::ArrowUp, "Tool library Bench"),
        (egui::Key::ArrowDown, "Tool library Shop"),
        (egui::Key::ArrowUp, "Tool library Bench"),
        (egui::Key::ArrowDown, "Tool library Shop"),
    ] {
        Script::new(&mut f.h).key("key", egui::Modifiers::NONE, key);
        assert_eq!(f.h.state().selected_node().as_deref(), Some(row), "{key:?}");
        assert!(!f.h.state().library_window_open(), "{key:?} on {row}");
        assert_eq!(shown(&f), "6 mm flat", "{key:?} on {row}");
    }
    assert_eq!(f.h.state().offered_tools(), offered);
    assert_eq!(f.ran().len(), n);
    // Enter on the focused row presses it, as a click does: the window opens at it.
    Script::new(&mut f.h).key("press the row", egui::Modifiers::NONE, egui::Key::Enter);
    assert!(f.h.state().library_window_open());
    assert_eq!(shown(&f), "6 mm flat");
    assert_eq!(
        f.h.state().library_window().unwrap().node,
        crate::tool_library::window::Node::library("Shop")
    );
    // And so does a click.
    f.click("Tool library Bench");
    assert_eq!(shown(&f), "bench end mill");
}

/// The row of a library that is not on this computer opens nothing and says why.
#[test]
fn a_missing_librarys_row_says_so_and_opens_nothing() {
    let mut f = Fixture::new(&linked_job("Elsewhere"), Some(shop(vec![shop_tool(20.0)])));
    f.open();
    f.click("Tool library Elsewhere");
    assert!(!f.h.state().library_window_open());
    assert_eq!(
        f.h.state().tool_library().tools[0]["tool"]["name"],
        "6 mm flat"
    );
    let messages = f.messages().join("\n");
    assert!(
        messages.contains("The tool library Elsewhere is not on this computer"),
        "{messages}"
    );
}

/// The copy a Tool choice adds names its library in the job in the same edit: Undo takes the
/// operation's change, the tool and the `libraries` entry back together. A new operation
/// with a library tool names the library just the same.
#[test]
fn a_tool_choices_copy_names_its_library_in_one_undo_step() {
    let mut f = Fixture::new(POCKET_JOB, Some(shop(vec![shop_tool(25.0)])));
    f.open();
    let before = f.job();
    assert!(before.get("libraries").is_none_or(|l| l == &json!([])));
    f.click("Operation pocket");
    Script::new(&mut f.h).choose("Tool", "flat6 (from your tool library, added as flat6-2)");
    f.click("Apply operation");
    assert_eq!(f.job()["libraries"], json!(["Shop"]));
    assert_eq!(f.undo_steps(), 1);
    f.click("Job");
    f.click("Undo");
    assert_eq!(f.job(), before);

    // A new operation: the library tool comes with it, and the job names the library.
    f.click("Toolpaths");
    f.click("Add pocket");
    Script::new(&mut f.h).choose("Tool", "flat6 (from your tool library, added as flat6-2)");
    Script::new(&mut f.h).type_into("Operation name", "second");
    Script::new(&mut f.h).type_into("Bottom (mm)", "-2");
    // The library's tool has no preset: the feeds are typed.
    Script::new(&mut f.h).type_into("Spindle (rpm)", "12000");
    Script::new(&mut f.h).type_into("Cut feed (mm/min)", "900");
    Script::new(&mut f.h).type_into("Plunge feed (mm/min)", "300");
    let steps = f.undo_steps();
    f.click("Add the operation");
    let job = f.job();
    assert_eq!(job["libraries"], json!(["Shop"]), "{:?}", f.messages());
    assert_eq!(job["tools"][1]["library"], "Shop");
    assert_eq!(job["setups"][0]["operations"][1]["tool"], "flat6-2");
    assert_eq!(f.undo_steps(), steps + 1);
}

/// A preset is saved to the library its tool is in, never to another: with two libraries
/// holding a tool of one id, the named one is written and the other is not; a named library
/// that is gone gets an error and nothing is written anywhere.
#[test]
fn feeds_are_saved_to_the_tools_own_library_or_nowhere() {
    use crate::tool_library::PendingFeeds;
    let mut f = Fixture::new(&linked_job("Shop"), Some(shop(vec![shop_tool(20.0)])));
    f.settings.store.borrow_mut().insert(BENCH.into(), bench());
    f.h.state_mut().reload_libraries();
    f.open();
    let preset = json!({
        "material": "aluminium", "rpm": 9000.0, "cut": 700.0, "plunge": 200.0,
        "step_down": 1.0, "step_over": 2.0
    });
    let stored = |f: &Fixture, name: &str| f.settings.store.borrow().get(name).cloned();
    let shop_before = stored(&f, SHOP);
    let pending = |library: &str| PendingFeeds {
        library: Some(library.to_owned()),
        tool: "flat6".to_owned(),
        preset: preset.clone(),
    };
    f.h.state_mut().library.feeds = Some(pending("Bench"));
    f.h.state_mut().answer_feeds(true);
    let bench_file: Value = serde_json::from_slice(&stored(&f, BENCH).unwrap()).unwrap();
    assert_eq!(bench_file["tools"][0]["presets"][0]["cut"], 700.0);
    assert_eq!(stored(&f, SHOP), shop_before);
    assert!(
        f.messages()
            .join("\n")
            .contains("the feeds saved as tool flat6's preset for aluminium in the library Bench"),
        "{:?}",
        f.messages()
    );

    // The library named is gone: an error, and neither file changes.
    let bench_before = stored(&f, BENCH);
    f.h.state_mut().library.feeds = Some(pending("Gone"));
    f.h.state_mut().answer_feeds(true);
    assert_eq!(stored(&f, SHOP), shop_before);
    assert_eq!(stored(&f, BENCH), bench_before);
    assert!(
        f.messages()
            .join("\n")
            .contains("the feeds were not saved: the tool library Gone is not there any more"),
        "{:?}",
        f.messages()
    );
}
