//! M2d.7: library files and optional T numbers. The merge of an imported library (new,
//! identical and clashing ids, with each answer of the prompt), the export's round trip, a
//! malformed file refused with nothing changed, libraries without numbers and with repeated
//! ones, a library tool's number set and cleared, and the numbers a copy into a job gets.

use super::*;
use crate::harness::EngineDispatch;
use crate::harness::FakeDialog;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
const JOB: &str = crate::abs!("/w/07/job.json");

/// A library tool as `tools.load` hands it out.
/// The library tool's T number field in the window.
const T_NUMBER: &str = "Tool number (T)";

pub(super) fn lib_tool(id: &str, number: Option<u64>, d: f64) -> Value {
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

pub(super) fn library_text(tools: &[Value]) -> Vec<u8> {
    // Named as the installation's first library is (`libraries.rs`).
    serde_json::to_vec_pretty(&json!({
        "schema": TOOLS_SCHEMA, "name": "My tools", "tools": tools
    }))
    .unwrap()
}

pub(super) fn ids(tools: &[Value]) -> Vec<&str> {
    tools.iter().map(|t| t["id"].as_str().unwrap()).collect()
}

// ---------------------------------------------------------------------------------------------
// The merge and the numbers, as functions.

/// New ids are added, identical tools left alone, and clashing ones kept, replaced or added
/// under a free id as answered.
#[test]
fn an_import_merges_new_identical_and_clashing_tools() {
    let mine = vec![
        lib_tool("flat3", Some(1), 3.0),
        lib_tool("flat6", Some(2), 6.0),
    ];
    let theirs = vec![
        lib_tool("flat6", Some(2), 6.5),
        lib_tool("flat3", Some(1), 3.0),
        lib_tool("ball4", None, 4.0),
    ];
    assert_eq!(
        sort_import(&mine, &theirs),
        Sorted {
            new: vec!["ball4".into()],
            same: vec!["flat3".into()],
            clashing: vec!["flat6".into()],
        }
    );
    let keep = merged(&mine, &theirs, Clash::KeepMine);
    assert_eq!(ids(&keep), ["flat3", "flat6", "ball4"]);
    assert_eq!(keep[1], mine[1]);
    let take = merged(&mine, &theirs, Clash::TakeTheirs);
    assert_eq!(ids(&take), ["flat3", "flat6", "ball4"]);
    assert_eq!(take[1], theirs[0]);
    let both = merged(&mine, &theirs, Clash::KeepBoth);
    // The copies and the new tools follow in the file's order.
    assert_eq!(ids(&both), ["flat3", "flat6", "flat6-2", "ball4"]);
    assert_eq!(both[1], mine[1]);
    assert_eq!(both[2]["tool"], theirs[0]["tool"]);
    // A free id skips the ids of both libraries.
    let theirs = vec![
        lib_tool("flat6", Some(2), 6.5),
        lib_tool("flat6-2", None, 7.0),
    ];
    let both = merged(&mine, &theirs, Clash::KeepBoth);
    assert_eq!(ids(&both), ["flat3", "flat6", "flat6-3", "flat6-2"]);
    // The same library imported changes nothing, whatever the answer.
    for c in [Clash::KeepMine, Clash::TakeTheirs, Clash::KeepBoth] {
        assert_eq!(merged(&mine, &mine, c), mine);
    }
}

/// A copy into a job keeps its T number where it is free there, and gets the next one after
/// the job's highest where it is taken or missing.
#[test]
fn a_copy_into_a_job_gets_a_free_t_number() {
    let job = json!({ "tools": [
        lib_tool("a", Some(1), 3.0),
        lib_tool("b", Some(4), 3.0),
    ] });
    let number = |t: Value| entry_for_job(&job, "Shop", &t)["tool"]["number"].clone();
    assert_eq!(number(lib_tool("c", Some(2), 6.0)), 2);
    assert_eq!(number(lib_tool("c", Some(4), 6.0)), 5);
    assert_eq!(number(lib_tool("c", None, 6.0)), 5);
    assert_eq!(
        entry_for_job(&json!({ "tools": [] }), "Shop", &lib_tool("c", None, 6.0))["tool"]["number"],
        1
    );
    // Past the format's largest number, the lowest free one.
    let top = BTreeSet::from([1, MAX_NUMBER]);
    assert_eq!(job_number(None, &top), 2);
    assert_eq!(job_number(Some(MAX_NUMBER + 1), &BTreeSet::new()), 1);
    // As the job model's rule.
    for own in [None, Some(1), Some(2), Some(9)] {
        let used = BTreeSet::from([1u64, 2, 5]);
        let used32: BTreeSet<u32> = used.iter().map(|n| *n as u32).collect();
        assert_eq!(
            job_number(own, &used),
            u64::from(pathcraft_job::job_number(own.map(|n| n as u32), &used32))
        );
    }
    assert_eq!(parse_number(" "), Ok(None));
    assert_eq!(parse_number("7"), Ok(Some(7)));
    for bad in ["0", "-1", "1.5", "T3", "99999999999"] {
        assert!(parse_number(bad).is_err(), "{bad}");
    }
}

// ---------------------------------------------------------------------------------------------
// Through the shell.

pub(super) struct Fixture {
    pub(super) h: Harness<'static, Shell>,
    files: SharedHost,
    settings: MemSettings,
    dialog: FakeDialog,
}

impl Fixture {
    /// The shell over the corpus 07 files, `extra` files and a store holding `stored` as the
    /// library (nothing: the demo tools), with the library's node selected.
    pub(super) fn new(stored: Option<&[u8]>, extra: &[(&str, &[u8])]) -> Fixture {
        let mut all = vec![
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ];
        all.extend_from_slice(extra);
        let files = SharedHost::with(&all);
        let settings = MemSettings::over(&files);
        if let Some(b) = stored {
            settings
                .store
                .borrow_mut()
                .insert(LIBRARY_NAME.into(), b.to_vec());
        }
        let dialog = FakeDialog::default();
        let engine = EngineDispatch::over(Box::new(files.clone()), library());
        let shell = Shell::new(Box::new(engine))
            .with_settings(Box::new(settings.clone()))
            .with_dialog(Box::new(dialog.clone()));
        let mut h = harness_sized(shell, TALL);
        h.run();
        let r = h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        h.state_mut().refresh();
        h.run();
        let mut f = Fixture {
            h,
            files,
            settings,
            dialog,
        };
        // The tool library window (M2d.8), where the library's files are imported and
        // exported.
        f.click("Job");
        f.click(OPEN);
        f
    }

    pub(super) fn click(&mut self, label: &str) {
        Script::new(&mut self.h).click(label);
    }

    pub(super) fn tools(&self) -> Vec<Value> {
        self.h.state().tool_library().tools.clone()
    }

    pub(super) fn stored(&self) -> Option<Vec<u8>> {
        self.settings.store.borrow().get(LIBRARY_NAME).cloned()
    }

    pub(super) fn ran(&self) -> Vec<String> {
        self.h
            .state()
            .log()
            .iter()
            .map(|r| r.id.clone())
            .filter(|id| id != "job.get" && id != "view.scene")
            .collect()
    }

    pub(super) fn codes(&self) -> Vec<String> {
        self.h
            .state()
            .messages()
            .current()
            .iter()
            .map(|m| m.code.clone())
            .collect()
    }

    pub(super) fn import(&mut self, path: &str) {
        assert!(self.h.state().library_window_open());
        self.dialog.pick(path);
        self.click(IMPORT);
    }

    fn prompt_open(&self) -> bool {
        self.h.state().tool_library().import.is_some()
    }
}

/// The export writes the library shown (`tools.save`, through the engine's host) as the file
/// `tools.check` hands out; a name without an extension gets `.json`. Imported again, it
/// changes nothing and stores nothing.
#[test]
fn an_exported_library_imports_as_it_was() {
    let mut f = Fixture::new(None, &[]);
    f.dialog.pick(crate::abs!("/w/out/my-tools"));
    f.click(EXPORT);
    assert_eq!(f.ran().last().map(String::as_str), Some("tools.save"));
    let (save, request) = f.dialog.asked.borrow().last().cloned().unwrap();
    assert!(save);
    assert_eq!(request.filters, LIBRARY_FILTERS);
    let written = f
        .files
        .files()
        .get(crate::abs!("/w/out/my-tools.json"))
        .cloned()
        .unwrap();
    let tools = f.tools();
    let back = f.h.state_mut().call(
        "tools.check",
        json!({ "library": { "schema": TOOLS_SCHEMA, "name": "My tools", "tools": tools } }),
    );
    // The file carries the library's name.
    assert_eq!(
        back.unwrap()["value"]["text"].as_str().unwrap().as_bytes(),
        &written[..]
    );
    assert!(f.codes().contains(&code::LIBRARY_SAVED.to_owned()));
    // Nothing of the store changed: an export only writes the file.
    assert!(f.stored().is_none());

    let before = f.tools();
    let n = f.ran().len();
    f.import(crate::abs!("/w/out/my-tools.json"));
    assert_eq!(f.ran()[n..], ["tools.load"]);
    assert!(!f.prompt_open());
    assert_eq!(f.tools(), before);
    assert!(f.stored().is_none());
    assert!(f.codes().contains(&code::NOTHING_CHANGED.to_owned()));
}

/// A file with new tools and none clashing is merged at once; one with clashing tools asks
/// once, naming them, and each answer merges as it says; Cancel imports nothing.
#[test]
fn clashing_tools_ask_once_per_import() {
    let mine = [
        lib_tool("flat3", Some(1), 3.0),
        lib_tool("flat6", Some(2), 6.0),
    ];
    let theirs = [
        lib_tool("flat6", Some(2), 6.5),
        lib_tool("flat3", Some(9), 3.0),
        lib_tool("ball4", None, 4.0),
    ];
    let only_new = [lib_tool("ball4", None, 4.0)];
    let file = library_text(&theirs);
    let new_file = library_text(&only_new);
    let start = library_text(&mine);
    let fresh = || {
        Fixture::new(
            Some(&start),
            &[
                (crate::abs!("/w/theirs.json"), &file),
                (crate::abs!("/w/new.json"), &new_file),
            ],
        )
    };

    // Only new tools: stored at once, no prompt.
    let mut f = fresh();
    let n = f.ran().len();
    f.import(crate::abs!("/w/new.json"));
    assert_eq!(f.ran()[n..], ["tools.load", "tools.check"]);
    assert!(!f.prompt_open());
    assert_eq!(ids(&f.tools()), ["flat3", "flat6", "ball4"]);
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(
        ids(stored["tools"].as_array().unwrap()),
        ["flat3", "flat6", "ball4"]
    );

    for (answer, want) in [
        (KEEP_MINE, vec!["flat3", "flat6", "ball4"]),
        (TAKE_THEIRS, vec!["flat3", "flat6", "ball4"]),
        (
            KEEP_BOTH,
            vec!["flat3", "flat6", "flat6-2", "flat3-2", "ball4"],
        ),
    ] {
        let mut f = fresh();
        let n = f.ran().len();
        f.import(crate::abs!("/w/theirs.json"));
        assert_eq!(f.ran()[n..], ["tools.load"], "{answer}");
        assert!(f.prompt_open());
        f.h.get_by_label("Tools of theirs.json differ from yours");
        f.h.get_by_label_contains("2 of its tools have the ids of tools in your library");
        f.h.get_by_label_contains("flat6, flat3");
        f.h.get_by_label("Its 1 new tool is added whatever you choose.");
        f.click(answer);
        assert!(!f.prompt_open());
        assert_eq!(f.ran()[n..], ["tools.load", "tools.check"], "{answer}");
        let tools = f.tools();
        assert_eq!(ids(&tools), want, "{answer}");
        match answer {
            KEEP_MINE => {
                assert_eq!(tools[0], mine[0]);
                assert_eq!(tools[1], mine[1]);
            }
            TAKE_THEIRS => {
                assert_eq!(tools[0], theirs[1]);
                assert_eq!(tools[1], theirs[0]);
            }
            _ => {
                assert_eq!(tools[0], mine[0]);
                assert_eq!(tools[2]["tool"], theirs[0]["tool"]);
                assert_eq!(tools[3]["tool"]["number"], 9);
            }
        }
        assert!(f.codes().contains(&code::LIBRARY_SAVED.to_owned()));
    }

    // Cancel: nothing runs, nothing changes.
    let mut f = fresh();
    f.import(crate::abs!("/w/theirs.json"));
    let n = f.ran().len();
    f.click(crate::basics::CANCEL);
    assert!(!f.prompt_open());
    assert_eq!(f.ran().len(), n);
    assert_eq!(f.tools(), mine.to_vec());
    assert_eq!(f.stored().unwrap(), start);
}

/// A file that is no library (not JSON, another format, a bad tool, too large, missing) is
/// an error, and the library and its store stay as they were; a cancelled dialog runs
/// nothing.
#[test]
fn a_malformed_import_changes_nothing() {
    let mine = [lib_tool("flat3", Some(1), 3.0)];
    let start = library_text(&mine);
    let mut bad_tool = lib_tool("flat9", Some(1), 9.0);
    bad_tool["tool"]["cutter"]["d"] = json!(-9);
    let bad = library_text(&[bad_tool]);
    let big = vec![b' '; MAX_LIBRARY_BYTES + 1];
    let job = POCKET_JOB;
    let mut f = Fixture::new(
        Some(&start),
        &[
            (crate::abs!("/w/garbage.json"), b"{ not json"),
            (crate::abs!("/w/job.json"), job),
            (crate::abs!("/w/bad.json"), &bad),
            (crate::abs!("/w/big.json"), &big),
            (crate::abs!("/w/bin.json"), &[0xff, 0xfe]),
        ],
    );
    for path in [
        crate::abs!("/w/garbage.json"),
        crate::abs!("/w/job.json"),
        crate::abs!("/w/bad.json"),
        crate::abs!("/w/big.json"),
        crate::abs!("/w/bin.json"),
        crate::abs!("/w/gone.json"),
    ] {
        f.import(path);
        assert!(!f.prompt_open(), "{path}");
        assert_eq!(f.ran().last().map(String::as_str), Some("tools.load"));
        assert!(!f.h.state().problem_lines().is_empty(), "{path}");
        assert_eq!(f.tools(), mine.to_vec(), "{path}");
        assert_eq!(f.stored().unwrap(), start, "{path}");
    }
    let n = f.ran().len();
    f.click(IMPORT);
    assert_eq!(f.ran().len(), n);
}

/// A stored library without T numbers and with one number on two tools reads; the inspector
/// shows a tool's number or "no T number"; *Apply T number* sets and clears it; a copy into
/// the job gets a number free there.
#[test]
fn library_t_numbers_are_optional() {
    let start = library_text(&[
        lib_tool("flat3", None, 3.0),
        lib_tool("flat4", Some(1), 4.0),
        lib_tool("flat5", Some(1), 5.0),
    ]);
    let mut f = Fixture::new(Some(&start), &[]);
    assert_eq!(f.h.state().tool_library().origin, Origin::Stored);
    assert_eq!(f.tools().len(), 3);
    f.click("Library tool flat3");
    let number = |f: &Fixture| f.h.get_by_label(T_NUMBER).value();
    assert_eq!(number(&f).as_deref(), Some(""));
    // A number the library refuses is marked at its field, and nothing is stored.
    Script::new(&mut f.h).type_into(T_NUMBER, "0");
    f.click(edit::APPLY);
    assert!(f.tools()[0]["tool"].get("number").is_none());
    assert!(f.h.state().library_edited(edit::MY_TOOLS, "flat3"));
    Script::new(&mut f.h).type_into(T_NUMBER, "7");
    f.click(edit::APPLY);
    assert_eq!(f.ran().last().map(String::as_str), Some("tools.check"));
    assert_eq!(f.tools()[0]["tool"]["number"], 7);
    assert_eq!(number(&f).as_deref(), Some("7"));
    Script::new(&mut f.h).type_into(T_NUMBER, "");
    f.click(edit::APPLY);
    assert!(f.tools()[0]["tool"].get("number").is_none());
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert!(stored["tools"][0]["tool"].get("number").is_none());

    // The corpus job has flat6 as T1: flat4 (T1) and flat3 (none) get T2 and T3, flat5 (T1
    // again) T4; the job validates.
    for id in ["flat4", "flat3", "flat5"] {
        f.click(&format!("Library tool {id}"));
        f.click("Add to job");
    }
    let job = f.h.state().job().cloned().unwrap();
    let numbers: Vec<&Value> = job["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["tool"]["number"])
        .collect();
    assert_eq!(numbers, [&json!(1), &json!(2), &json!(3), &json!(4)]);
    let v = f.h.state_mut().call("job.validate", json!({ "job": job }));
    assert!(v.is_ok(), "{v:?}");
}

/// A library that holds laser heads (M5.10) keeps them: the window opens on it and counts
/// them, a change to a tool stores them again, an export writes them, and an import of a file
/// with lasers takes its tools and says that it left the lasers out.
#[test]
fn a_librarys_lasers_are_kept_through_every_change() {
    let laser = |id: &str| {
        json!({
            "id": id,
            "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20.0 },
            "notes": "measured"
        })
    };
    let with_lasers = |tools: &[Value], lasers: &[Value]| {
        serde_json::to_vec_pretty(
            &json!({ "schema": TOOLS_SCHEMA, "tools": tools, "lasers": lasers }),
        )
        .unwrap()
    };
    let start = with_lasers(&[lib_tool("flat3", None, 3.0)], &[laser("diode")]);
    let theirs = with_lasers(
        &[lib_tool("ball4", None, 4.0)],
        &[laser("co2"), laser("fibre")],
    );
    let mut f = Fixture::new(Some(&start), &[(crate::abs!("/w/theirs.json"), &theirs)]);
    assert_eq!(f.h.state().tool_library().origin, Origin::Stored);
    assert_eq!(f.h.state().tool_library().lasers, [laser("diode")]);
    f.h.get_by_label("1 laser head kept in the library");

    // A change to a tool stores the lasers with it.
    f.click("Library tool flat3");
    Script::new(&mut f.h).type_into(T_NUMBER, "7");
    f.click(edit::APPLY);
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(stored["tools"][0]["tool"]["number"], 7);
    assert_eq!(stored["lasers"], json!([laser("diode")]));

    // An export writes them.
    f.dialog.pick(crate::abs!("/w/out/mine.json"));
    f.click(EXPORT);
    let written: Value = serde_json::from_slice(
        &f.files
            .files()
            .get(crate::abs!("/w/out/mine.json"))
            .cloned()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(written["lasers"], json!([laser("diode")]));

    // An import takes the file's tools, leaves its lasers out and says so; mine stay.
    f.import(crate::abs!("/w/theirs.json"));
    assert_eq!(ids(&f.tools()), ["flat3", "ball4"]);
    assert!(
        f.codes().contains(&code::LASERS_NOT_IMPORTED.to_owned()),
        "{:?}",
        f.codes()
    );
    let stored: Value = serde_json::from_slice(&f.stored().unwrap()).unwrap();
    assert_eq!(stored["lasers"], json!([laser("diode")]));
    assert_eq!(f.h.state().tool_library().lasers, [laser("diode")]);
}

/// A library without lasers is stored without a `lasers` key, as before the laser existed.
#[test]
fn a_library_without_lasers_stores_no_laser_key() {
    let start = library_text(&[lib_tool("flat3", None, 3.0)]);
    let mut f = Fixture::new(Some(&start), &[]);
    f.click("Library tool flat3");
    Script::new(&mut f.h).type_into(T_NUMBER, "7");
    f.click(edit::APPLY);
    let stored = String::from_utf8(f.stored().unwrap()).unwrap();
    assert!(!stored.contains("laser"), "{stored}");
    assert!(f.h.state().tool_library().lasers.is_empty());
}
