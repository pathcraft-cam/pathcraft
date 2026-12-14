//! M2i.9: the Preferences in groups, the search and the *Tool libraries* group.

use super::*;
use crate::Shell;
use crate::harness::EngineDispatch;
use crate::harness::FakeFolders;
use crate::harness::Harness;
use crate::harness::MEM_SETTINGS_FOLDER;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::prefs::APPLY;
use crate::prefs::PREFERENCES;
use crate::prefs::PREFS_NAME;
use crate::prefs::Prefs;
use serde_json::Value;
use serde_json::json;

const DIR: &str = pathcraft_engine::libraries::LIBRARY_DIR;

fn library_file(name: &str, tools: usize) -> Vec<u8> {
    let tools: Vec<Value> = (0..tools)
        .map(|i| {
            json!({
                "id": format!("t{i}"),
                "tool": {
                    "number": i + 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                    "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                    "flutes": 2, "center_cutting": true
                }
            })
        })
        .collect();
    json!({ "schema": "pathcraft.tools/1", "name": name, "tools": tools })
        .to_string()
        .into_bytes()
}

struct Fixture {
    h: Harness<'static, Shell>,
    settings: MemSettings,
    folders: FakeFolders,
}

impl Fixture {
    /// The shell over a settings store holding the libraries `libs` (file, name, tools) and
    /// the preferences `prefs`.
    fn new(libs: &[(&str, &str, usize)], prefs: Option<Prefs>) -> Fixture {
        let files = SharedHost::default();
        let settings = MemSettings::over(&files);
        for (file, name, n) in libs {
            settings
                .store
                .borrow_mut()
                .insert(format!("{DIR}/{file}"), library_file(name, *n));
        }
        if let Some(p) = prefs {
            settings
                .store
                .borrow_mut()
                .insert(PREFS_NAME.into(), p.to_bytes());
        }
        let folders = FakeFolders::default();
        let engine = EngineDispatch::over(Box::new(files), library());
        let shell = Shell::new(Box::new(engine))
            .with_settings(Box::new(settings.clone()))
            .with_file_manager(Box::new(folders.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        Fixture {
            h,
            settings,
            folders,
        }
    }

    fn script(&mut self) -> Script<'_, 'static> {
        Script::new(&mut self.h)
    }

    fn open(&mut self, g: Group) {
        let mut s = self.script();
        s.click(PREFERENCES);
        s.click(&group_label(g));
    }

    fn drawn(&self) -> Vec<&'static str> {
        self.h.state().prefs.drawn.clone()
    }

    fn stored(&self) -> Prefs {
        let bytes = self
            .settings
            .store
            .borrow()
            .get(PREFS_NAME)
            .cloned()
            .unwrap_or_default();
        Prefs::parse(&bytes).0
    }

    fn names(&self) -> Vec<String> {
        self.h
            .state()
            .ordered_libraries()
            .iter()
            .map(|l| l.name.clone())
            .collect()
    }
}

/// Every group shows exactly its rows of [`ROWS`]: each row drawn is one of the group's, and
/// each of the group's rows is drawn.
#[test]
fn every_group_draws_its_rows() {
    let mut f = Fixture::new(&[("shop.json", "Shop", 2)], None);
    f.script().click(PREFERENCES);
    for g in Group::ALL {
        f.script().click(&group_label(g));
        let mut drawn = f.drawn();
        drawn.sort_unstable();
        let mut expect: Vec<&str> = ROWS
            .iter()
            .filter(|r| r.group == g)
            .map(|r| r.label)
            .collect();
        expect.sort_unstable();
        assert_eq!(drawn, expect, "{g:?}");
    }
    // Every row is in a group the list has, and no label twice.
    let mut labels: Vec<&str> = ROWS.iter().map(|r| r.label).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), ROWS.len());
}

/// The search: by a row's label, by its words, by a group's title, case aside; the groups
/// without a match leave the list; nothing found says so; an empty search shows all.
#[test]
fn the_search_finds_rows_by_label_words_and_group() {
    assert_eq!(groups_matching(""), Group::ALL.to_vec());
    assert_eq!(groups_matching("STEPOVER"), [Group::NewJobs]);
    assert_eq!(groups_matching("crash"), [Group::General]);
    assert_eq!(
        groups_matching("folder"),
        [Group::ToolLibraries, Group::Files]
    );
    assert_eq!(groups_matching("machines"), [Group::Machines]);
    assert!(groups_matching("zebra").is_empty());
    // Every word must be found.
    assert_eq!(groups_matching("lead out"), [Group::NewJobs]);

    let mut f = Fixture::new(&[], None);
    let mut s = f.script();
    s.click(PREFERENCES);
    s.type_into(SEARCH, "allowance");
    assert!(s.h.query_by_label(&group_label(Group::General)).is_none());
    s.h.get_by_label(&group_label(Group::NewJobs));
    let mut drawn = f.drawn();
    drawn.sort_unstable();
    assert_eq!(
        drawn,
        [
            crate::prefs::new_op::ALLOWANCE_XY,
            crate::prefs::new_op::ALLOWANCE_Z
        ]
    );
    let mut s = f.script();
    s.type_into(SEARCH, "zebra");
    s.h.get_by_label(NO_MATCH);
    assert!(f.drawn().is_empty());
    let mut s = f.script();
    s.type_into(SEARCH, "");
    assert_eq!(f.h.query_all_by_label_contains(GROUP_ENTRY).count(), 7);
}

/// The order: *move up* and *move down* change the list, applied and stored as
/// `tool_libraries.order`; the libraries the order does not name come after, by file; a name
/// no longer there is dropped from what is stored.
#[test]
fn the_libraries_order_is_moved_applied_and_stored() {
    let stored = Prefs {
        library_order: vec!["Gone".into(), "Bench".into()],
        ..Prefs::default()
    };
    let mut f = Fixture::new(
        &[
            ("a.json", "Shop", 1),
            ("b.json", "Bench", 0),
            ("c.json", "Lathe", 3),
        ],
        Some(stored),
    );
    assert_eq!(f.names(), ["Bench", "Shop", "Lathe"]);
    f.open(Group::ToolLibraries);
    let mut s = f.script();
    assert!(
        s.h.get_by_label(&move_up("Bench"))
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        s.h.get_by_label(&move_down("Lathe"))
            .accesskit_node()
            .is_disabled()
    );
    s.click(&move_up("Lathe"));
    s.click(&move_up("Lathe"));
    s.click(APPLY);
    assert_eq!(f.names(), ["Lathe", "Bench", "Shop"]);
    assert_eq!(f.stored().library_order, ["Lathe", "Bench", "Shop"]);
}

/// The default libraries of a new job: ticked, applied and stored in the libraries' order;
/// *New job* sends them to `job.new` as names, and the new job has the same tools as one
/// without them. A default that is not a library here is a start-up notice and is not sent.
#[test]
fn a_new_job_uses_the_default_libraries_names_only() {
    let mut f = Fixture::new(&[("a.json", "Shop", 2), ("b.json", "Bench", 1)], None);
    f.script().click("Start a new job");
    let plain = f.h.state().job().cloned().expect("job");
    f.open(Group::ToolLibraries);
    let mut s = f.script();
    s.click(&use_in_new_jobs("Shop"));
    s.click(&use_in_new_jobs("Bench"));
    s.click(APPLY);
    // In the libraries' order (by file: a.json, b.json).
    assert_eq!(f.stored().libraries, ["Shop", "Bench"]);
    let from = f.h.state().log().len();
    let mut s = f.script();
    s.click("New job");
    if s.h.query_by_label(crate::basics::DONT_SAVE).is_some() {
        s.click(crate::basics::DONT_SAVE);
    }
    let sent: Vec<Value> = f.h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.new")
        .map(|r| r.params["libraries"].clone())
        .collect();
    assert_eq!(sent, [json!(["Shop", "Bench"])]);
    let job = f.h.state().job().cloned().expect("job");
    assert_eq!(job["libraries"], json!(["Shop", "Bench"]));
    assert_eq!(job["tools"], plain["tools"]);

    // A stale default: a notice at start, and not sent.
    let stale = Prefs {
        libraries: vec!["Gone".into(), "Shop".into()],
        ..Prefs::default()
    };
    let mut f = Fixture::new(&[("a.json", "Shop", 2)], Some(stale));
    assert!(
        f.h.state()
            .notices()
            .iter()
            .any(|n| n.contains("`Gone`") && n.contains("new job")),
        "{:?}",
        f.h.state().notices()
    );
    let from = f.h.state().log().len();
    f.script().click("Start a new job");
    let sent: Vec<Value> = f.h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.new")
        .map(|r| r.params["libraries"].clone())
        .collect();
    assert_eq!(sent, [json!(["Shop"])]);
}

/// *Add library* adds one at once; *Remove* asks first: *Keep library* keeps it, *Remove
/// library* sets its file aside as `.removed` (never over a file that is there: `.removed.1`
/// then), and the library is gone after a reload; a failed rename is an error and the library
/// stays.
#[test]
fn libraries_are_added_and_set_aside_on_removal() {
    let mut f = Fixture::new(&[("shop.json", "Shop", 2)], None);
    f.settings
        .store
        .borrow_mut()
        .insert(format!("{DIR}/shop.json.removed"), b"an older one".to_vec());
    f.open(Group::ToolLibraries);
    let mut s = f.script();
    s.type_into(NEW_LIBRARY, "Bench");
    s.click(ADD_LIBRARY);
    // By file: bench.json, shop.json.
    assert_eq!(f.names(), ["Bench", "Shop"]);
    let mut s = f.script();
    s.click(&remove("Shop"));
    s.h.get_by_label_contains("Jobs that use it keep their own copies");
    s.click(REMOVE_KEEP);
    assert_eq!(f.names(), ["Bench", "Shop"]);
    let mut s = f.script();
    s.click(&remove("Shop"));
    s.click(REMOVE_CONFIRM);
    assert_eq!(f.names(), ["Bench"]);
    {
        let store = f.settings.store.borrow();
        assert!(!store.contains_key(&format!("{DIR}/shop.json")));
        assert_eq!(
            store
                .get(&format!("{DIR}/shop.json.removed"))
                .map(Vec::as_slice),
            Some(&b"an older one"[..])
        );
        assert!(store.contains_key(&format!("{DIR}/shop.json.removed.1")));
    }
    f.h.state_mut().reload_libraries();
    assert_eq!(f.names(), ["Bench"]);

    // A rename that fails: an error, and the library stays.
    *f.settings.fail.borrow_mut() = Some("read-only".to_owned());
    let mut s = f.script();
    s.click(&remove("Bench"));
    s.click(REMOVE_CONFIRM);
    assert_eq!(f.names(), ["Bench"]);
    assert!(
        f.h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("was not removed") && l.contains("read-only")),
        "{:?}",
        f.h.state().problem_lines()
    );
}

/// Every free name taken: the removal is refused with an error, never a loop.
#[test]
fn a_removal_with_no_free_name_is_refused() {
    let mut f = Fixture::new(&[("shop.json", "Shop", 0)], None);
    for i in 0..crate::libraries::MAX_SET_ASIDE {
        let name = match i {
            0 => format!("{DIR}/shop.json.removed"),
            n => format!("{DIR}/shop.json.removed.{n}"),
        };
        f.settings.store.borrow_mut().insert(name, Vec::new());
    }
    assert!(!f.h.state_mut().remove_library("Shop"));
    assert_eq!(f.names(), ["Shop"]);
    assert!(
        f.h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("numbered names are taken")),
        "{:?}",
        f.h.state().problem_lines()
    );
}

/// *Open tool libraries folder* and *Open configuration folder* show the folders in the file
/// manager; a file manager that fails is an error.
#[test]
fn the_folders_open_in_the_file_manager() {
    let mut f = Fixture::new(&[], None);
    f.open(Group::ToolLibraries);
    f.script().click(OPEN_LIBRARY_FOLDER);
    f.script().click(&group_label(Group::Files));
    f.script().click(OPEN_CONFIG_FOLDER);
    assert_eq!(
        *f.folders.shown.borrow(),
        [
            format!("{MEM_SETTINGS_FOLDER}/{DIR}"),
            MEM_SETTINGS_FOLDER.to_owned()
        ]
    );
    *f.folders.fail.borrow_mut() = Some("no file manager".to_owned());
    f.script().click(OPEN_CONFIG_FOLDER);
    assert!(
        f.h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("cannot be shown")),
        "{:?}",
        f.h.state().problem_lines()
    );
}

/// D120: neither the libraries' order nor the defaults of a new job change a program: a
/// corpus job gives the same `job.run` result under them as without them.
#[test]
fn the_library_preferences_never_change_a_program() {
    const JOB: &str = "/w/job.json";
    let files = || {
        SharedHost::with(&[
            (
                JOB,
                include_bytes!("../../../../../corpus/07-pocket-rect/job.json"),
            ),
            (
                "/w/part.dxf",
                include_bytes!("../../../../../corpus/07-pocket-rect/part.dxf"),
            ),
        ])
    };
    let run = |prefs: Option<Prefs>| {
        let files = files();
        let settings = MemSettings::over(&files);
        for (file, name) in [("a.json", "Shop"), ("b.json", "Bench")] {
            settings
                .store
                .borrow_mut()
                .insert(format!("{DIR}/{file}"), library_file(name, 1));
        }
        if let Some(p) = prefs {
            settings
                .store
                .borrow_mut()
                .insert(PREFS_NAME.into(), p.to_bytes());
        }
        let engine = EngineDispatch::over(Box::new(files), library());
        let shell = Shell::new(Box::new(engine)).with_settings(Box::new(settings));
        let mut h = harness_sized(shell, TALL);
        h.run();
        let r = h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        h.state_mut().refresh();
        h.run();
        let job = h.state().job().cloned();
        let out = h
            .state_mut()
            .call("job.run", json!({ "session": true }))
            .expect("job.run");
        (job, out)
    };
    let plain = run(None);
    let with = run(Some(Prefs {
        library_order: vec!["Shop".into(), "Bench".into()],
        libraries: vec!["Bench".into()],
        ..Prefs::default()
    }));
    assert_eq!(plain, with);
}
