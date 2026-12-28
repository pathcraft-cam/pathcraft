//! M2k.1 (D148): *Send to machine*, through the headless harness, with a stand-in sender: this
//! test binary itself, started as the sender's program, runs [`stand_in`] alone, which records
//! the arguments it was given in a file the test reads. It is a real process start, with no
//! shell, on every system the tests run on.

use crate::Shell;
use crate::bottom_tests::Files;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::dispatch;
use crate::bottom_tests::open;
use crate::harness::FakeDialog;
use crate::harness::Harness;
use crate::harness::MemSettings;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::pick_file;
use crate::messages::code;
use crate::prefs::PREFS_NAME;
use crate::prefs::PREFS_SCHEMA;
use crate::send::SEND;
use crate::send::SENDER;
use crate::send::SendHost;
use crate::send::start_process;
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// The argument that tells [`stand_in`] where to record what it was given.
const RECORD: &str = "pathcraft-record:";
/// How often, and how far apart, a test looks for what the stand-in recorded: a minute at most.
const STAND_IN_POLLS: u32 = 3000;
const STAND_IN_POLL: Duration = Duration::from_millis(20);
/// The cache folder of the tests, with a space in it.
const CACHE: &str = crate::abs!("/cache dir/pathcraft");

/// The stand-in sender. Run by the tests below as `<this binary> --exact send_tests::stand_in
/// --ignored pathcraft-record:<file> <the program's file>`; it writes its arguments, one per
/// line, to `<file>`. Run any other way it does nothing.
#[test]
#[ignore = "the stand-in G-code sender: run by the send tests, not on its own"]
fn stand_in() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(record) = args.iter().find_map(|a| a.strip_prefix(RECORD)) else {
        return;
    };
    let tmp = format!("{record}.tmp");
    std::fs::write(&tmp, args.join("\n")).unwrap();
    std::fs::rename(&tmp, record).unwrap();
}

/// A sender started: its program and arguments.
type Start = (String, Vec<String>);

/// The send host of the tests: the cache folder in memory (the engine writes the file through
/// the test's `Files`), the sender started as the desktop app starts it, and each start noted.
#[derive(Clone)]
struct TestSend {
    folder: Result<String, String>,
    started: Rc<RefCell<Vec<Start>>>,
}

impl TestSend {
    fn new() -> TestSend {
        TestSend {
            folder: Ok(CACHE.to_owned()),
            started: Rc::default(),
        }
    }
}

impl SendHost for TestSend {
    fn folder(&mut self) -> Result<String, String> {
        self.folder.clone()
    }

    fn start(&mut self, program: &str, args: &[String]) -> Result<(), String> {
        self.started
            .borrow_mut()
            .push((program.to_owned(), args.to_vec()));
        start_process(program, args)
    }
}

/// Where the stand-in of test `name` records its arguments: a fresh folder of the system's
/// temporary folder, with a space in its name.
fn record_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pathcraft send {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("args.txt")
}

/// The sender's command line that starts the stand-in, quoted as a user quotes a path with
/// spaces.
fn stand_in_line(record: &std::path::Path) -> String {
    let exe = std::env::current_exe().unwrap();
    format!(
        "\"{}\" --exact send_tests::stand_in --ignored \"{RECORD}{}\" {{file}}",
        exe.display(),
        record.display()
    )
}

/// What the stand-in recorded, once it has.
fn recorded(record: &std::path::Path) -> Vec<String> {
    let mut polls = 0;
    while !record.exists() {
        polls += 1;
        assert!(
            polls < STAND_IN_POLLS,
            "the stand-in sender recorded nothing"
        );
        std::thread::sleep(STAND_IN_POLL);
    }
    let text = std::fs::read_to_string(record).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// The shell over `files`, with a fake file dialog, the preferences `sender` stored and the
/// test's send host when given.
fn ui_with(
    files: &Files,
    sender: Option<&str>,
    send: Option<&TestSend>,
) -> Harness<'static, Shell> {
    let settings = MemSettings::over(&SharedHost::default());
    let mut prefs = json!({ "schema": PREFS_SCHEMA });
    if let Some(s) = sender {
        prefs["sender"] = json!(s);
    }
    settings
        .store
        .borrow_mut()
        .insert(PREFS_NAME.to_owned(), serde_json::to_vec(&prefs).unwrap());
    let mut shell = Shell::new(Box::new(dispatch(files)))
        .with_dialog(Box::new(FakeDialog::default()))
        .with_settings(Box::new(settings));
    if let Some(s) = send {
        shell = shell.with_send_host(Box::new(s.clone()));
    }
    crate::harness::harness_sized(shell, [1400.0, 1000.0])
}

fn has_message(h: &Harness<'_, Shell>, code: &str) -> bool {
    h.state().messages().all().any(|m| m.code == code)
}

/// The exit criterion: *Send to machine* writes the program to the cache folder byte for byte
/// as *Export G-code…* writes it, through the same `job.run`, and starts the configured
/// program directly with that file's path, spaces in it and in the program's path included.
/// A second send overwrites the file and starts the sender again; the file stays.
#[test]
fn the_sender_gets_a_file_byte_identical_to_the_export() {
    let files = block_files();
    let send = TestSend::new();
    let record = record_path("identical");
    let line = stand_in_line(&record);
    let mut h = ui_with(&files, Some(&line), Some(&send));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    assert_eq!(h.state().send_ready(), Ok(()));
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    let exported = files.get(crate::abs!("/out/block.nc")).unwrap();

    let from = h.state().log().len();
    click(&mut h, "Job");
    click(&mut h, SEND);
    let sent_path = format!("{CACHE}{}block.nc", std::path::MAIN_SEPARATOR);
    let sent = files.get(&sent_path).expect("the file in the cache folder");
    assert_eq!(sent, exported, "byte-identical to Export's file");
    // The same command Export runs, with the cache folder's file.
    let runs: Vec<_> = h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.run")
        .map(|r| r.params.clone())
        .collect();
    assert_eq!(
        runs,
        [json!({ "session": true, "setup": "top", "output": sent_path })]
    );
    let args = recorded(&record);
    assert_eq!(
        args,
        [
            "--exact".to_owned(),
            "send_tests::stand_in".to_owned(),
            "--ignored".to_owned(),
            format!("{RECORD}{}", record.display()),
            sent_path.clone(),
        ]
    );
    let exe = std::env::current_exe().unwrap();
    assert_eq!(send.started.borrow()[0].0, exe.display().to_string());
    assert!(
        has_message(&h, code::SENT),
        "{:?}",
        h.state().problem_lines()
    );
    assert!(
        matches!(h.state().last_send(), Some(Ok(t)) if t.contains(&sent_path)),
        "{:?}",
        h.state().last_send()
    );

    // Again, from the Program's inspector: the file is written over, the sender starts again.
    std::fs::remove_file(&record).unwrap();
    click(&mut h, "Program of top");
    // The ribbon's is drawn first, the inspector's second.
    assert_eq!(h.get_all_by_label(SEND).count(), 2);
    h.get_all_by_label(SEND).nth(1).unwrap().click();
    h.run();
    assert_eq!(recorded(&record).last(), Some(&sent_path));
    assert_eq!(send.started.borrow().len(), 2);
    assert_eq!(files.get(&sent_path).unwrap(), exported);
    let _ = std::fs::remove_dir_all(record.parent().unwrap());
}

/// *Send to machine* is enabled exactly when Export is: not before the program is calculated,
/// and not while verification fails, with Export's reason in its tooltip, in the ribbon and in
/// the Program's inspector. A click there (a control request, say) sends nothing.
#[test]
fn send_is_disabled_for_an_unverified_program() {
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, Some("sender {file}"), Some(&send));
    open(&mut h, block_job(100.0, true));
    let why = h.state().export_lock().unwrap();
    assert_eq!(h.state().send_ready(), Err(format!("Export locked: {why}")));
    click(&mut h, "Job");
    assert!(
        h.get_all_by_label(SEND)
            .all(|n| n.accesskit_node().is_disabled())
    );

    // The clamp in the facing passes' way: the oracle blocks the program.
    click(&mut h, "Calculate all");
    let why = h.state().export_lock().expect("export locked");
    assert!(why.contains("failed"), "{why}");
    let bar = h.state().program_bar().unwrap();
    let export = bar
        .actions
        .iter()
        .find(|(l, _)| *l == crate::program_bar::EXPORT)
        .map(|(_, r)| r.clone())
        .unwrap();
    assert_eq!(h.state().send_ready(), export, "Export's reason");
    click(&mut h, "Job");
    click(&mut h, "Program of top");
    assert_eq!(
        h.get_all_by_label(SEND).count(),
        2,
        "the ribbon's and the inspector's"
    );
    assert!(
        h.get_all_by_label(SEND)
            .all(|n| n.accesskit_node().is_disabled())
    );

    // Called anyway: refused with the lock, nothing written, nothing started.
    h.state_mut().send_to_machine();
    h.run();
    assert!(has_message(&h, code::EXPORT_LOCKED));
    assert!(files.written().is_empty(), "{:?}", files.written());
    assert!(send.started.borrow().is_empty());

    // Without a send host (an app that cannot start programs) it is disabled too.
    let files = block_files();
    let mut h = ui_with(&files, Some("sender {file}"), None);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    assert_eq!(h.state().export_lock(), None);
    assert!(h.state().send_ready().is_err());
    click(&mut h, "Job");
    assert!(
        h.get_all_by_label(SEND)
            .all(|n| n.accesskit_node().is_disabled())
    );
}

/// A command line without `{file}` is an error at the preference: the dialog shows it under
/// the field and does not apply it; a stored one is a start-up notice and no sender. Without a
/// sender, *Send to machine* says so and opens the preferences at it.
#[test]
fn a_missing_placeholder_is_an_error_at_the_preference() {
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, None, Some(&send));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    click(&mut h, "Job");
    // No sender set: the click explains and opens the preferences at the sender's field.
    click(&mut h, SEND);
    assert!(has_message(&h, code::NO_SENDER));
    assert!(
        files.written().is_empty(),
        "nothing written: {:?}",
        files.written()
    );
    assert!(h.state().prefs_open());
    let mut s = Script::new(&mut h);
    s.type_into(SENDER, "\"/opt/my sender/run\" --open");
    let error = "G-code sender: The command line has no {file}";
    assert!(
        h.query_all_by_label_contains(error).count() >= 1,
        "the error is shown at the field"
    );
    assert!(
        h.get_by_label(crate::prefs::APPLY)
            .accesskit_node()
            .is_disabled()
    );
    // An empty program is the field's error too.
    Script::new(&mut h).type_into(SENDER, "\"\" {file}");
    assert!(h.query_all_by_label_contains("is empty").count() >= 1);
    // With {file} it applies.
    Script::new(&mut h).type_into(SENDER, "\"/opt/my sender/run\" --open {file}");
    click(&mut h, crate::prefs::APPLY);
    assert_eq!(
        h.state().prefs().sender.as_deref(),
        Some("\"/opt/my sender/run\" --open {file}")
    );

    // A stored line without the placeholder: a start-up notice, and no sender.
    let files = block_files();
    let h = ui_with(&files, Some("sender --open"), Some(&send));
    assert_eq!(h.state().prefs().sender, None);
    assert!(
        h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("G-code sender") && l.contains("has no {file}")),
        "{:?}",
        h.state().problem_lines()
    );
}

/// A sender that cannot be started is an error with the system's message; the file stays
/// written for the user to open.
#[test]
fn a_sender_that_does_not_start_is_an_error_with_the_systems_message() {
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, Some("pathcraft-no-such-sender {file}"), Some(&send));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    click(&mut h, "Job");
    click(&mut h, SEND);
    assert!(has_message(&h, code::SEND_FAILED));
    let sent_path = format!("{CACHE}{}block.nc", std::path::MAIN_SEPARATOR);
    assert!(
        h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains(&sent_path)
                && l.contains("pathcraft-no-such-sender could not be started: ")),
        "{:?}",
        h.state().problem_lines()
    );
    assert!(files.get(&sent_path).is_some());
    // No cache folder: said so, nothing written.
    let files = block_files();
    let mut none = TestSend::new();
    none.folder = Err("no HOME".to_owned());
    let mut h = ui_with(&files, Some("sender {file}"), Some(&none));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    click(&mut h, "Job");
    click(&mut h, SEND);
    assert!(has_message(&h, code::NO_SENDER));
    assert!(files.written().is_empty());
    assert!(none.started.borrow().is_empty());
}

/// The job's name comes from the job file and is hostile: a name that climbs out of the cache
/// folder or is an absolute path is written as one file right in the cache folder, never over
/// another file (the program of another job, say).
#[test]
fn a_hostile_job_name_stays_in_the_cache_folder() {
    for name in [
        "../../../out/fixture",
        crate::abs!("/out/fixture"),
        "sub/fixture",
        "..",
    ] {
        let files = block_files();
        let send = TestSend::new();
        let mut h = ui_with(&files, Some("sender {file}"), Some(&send));
        let mut job = block_job(100.0, false);
        job["meta"]["name"] = json!(name);
        open(&mut h, job);
        click(&mut h, "Calculate all");
        click(&mut h, "Job");
        click(&mut h, SEND);
        let written = files.written();
        assert_eq!(written.len(), 1, "{name}: {written:?}");
        let path = std::path::Path::new(&written[0]);
        assert_eq!(path.parent(), Some(std::path::Path::new(CACHE)), "{name}");
        assert_eq!(
            written[0],
            format!(
                "{CACHE}{}{}",
                std::path::MAIN_SEPARATOR,
                crate::send::file_name(&format!("{name}.nc"))
            )
        );
        assert!(
            files.get(crate::abs!("/out/fixture.nc")).is_none(),
            "{name}"
        );
        assert_eq!(send.started.borrow().len(), 1, "{name}");
        assert_eq!(send.started.borrow()[0].1, [written[0].clone()], "{name}");
    }
}

/// The block job with a second tool and a second facing pass with it: two files, one per tool.
fn two_tool_job() -> serde_json::Value {
    let mut job = block_job(100.0, false);
    let mut t2 = job["tools"][0].clone();
    t2["id"] = json!("flat3");
    t2["tool"]["number"] = json!(2);
    t2["tool"]["name"] = json!("3 mm flat");
    t2["tool"]["cutter"]["d"] = json!(3);
    t2["tool"]["shank_d"] = json!(3);
    job["tools"].as_array_mut().unwrap().push(t2);
    let mut op = job["setups"][0]["operations"][0].clone();
    op["id"] = json!("op-2");
    op["tool"] = json!("flat3");
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(op);
    job
}

/// A program split into a file per tool change is written, but the sender, which takes one
/// file, is not started: the error names the files, in the order to run them.
#[test]
fn a_program_of_several_files_starts_no_sender() {
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, Some("sender {file}"), Some(&send));
    open(&mut h, two_tool_job());
    click(&mut h, "Calculate all");
    assert_eq!(h.state().send_ready(), Ok(()));
    click(&mut h, "Job");
    click(&mut h, SEND);
    assert!(send.started.borrow().is_empty());
    assert!(has_message(&h, code::SEND_FAILED));
    let sep = std::path::MAIN_SEPARATOR;
    let t1 = format!("{CACHE}{sep}block.T1.nc");
    let t2 = format!("{CACHE}{sep}block.T2.nc");
    assert_eq!(files.written(), [t1.clone(), t2.clone()]);
    assert!(
        h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("wrote 2 files, one per tool change")
                && l.contains(&format!("{t1}, {t2}"))),
        "{:?}",
        h.state().problem_lines()
    );
}

/// D61 for *Send to machine*: a program out of date asks to recalculate first; *Cancel* sends
/// nothing; *Recalculate* calculates, then writes the newly verified program and starts the
/// sender with it. A recalculation that fails verification writes and starts nothing.
#[test]
fn a_program_out_of_date_is_recalculated_before_it_is_sent() {
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, Some("sender {file}"), Some(&send));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": 1000 } } }),
    );
    assert!(changed.is_some());
    h.run();
    assert_eq!(
        h.state().send_ready(),
        Ok(()),
        "out of date does not lock it"
    );
    click(&mut h, "Job");
    click(&mut h, SEND);
    let ask = h.state().recalculate_prompt().cloned().unwrap();
    assert_eq!(ask.via, crate::export::Via::Send);
    click(&mut h, crate::export::CANCEL);
    assert!(files.written().is_empty());
    assert!(send.started.borrow().is_empty());

    let from = h.state().log().len();
    click(&mut h, SEND);
    click(&mut h, crate::export::RECALCULATE);
    let sent = format!("{CACHE}{}block.nc", std::path::MAIN_SEPARATOR);
    let runs: Vec<_> = h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.run")
        .map(|r| r.params.clone())
        .collect();
    assert_eq!(
        runs,
        [
            json!({ "session": true, "setup": "top" }),
            json!({ "session": true, "setup": "top", "output": sent }),
        ]
    );
    let shown = h.state().program_files("top");
    let bytes = files.get(&sent).unwrap();
    assert_eq!(bytes, shown[0].1.as_bytes(), "the newly verified program");
    assert!(shown[0].1.contains("F1000"));
    assert_eq!(send.started.borrow().len(), 1);

    // A clamp in the facing passes' way: out of date, and the recalculation fails.
    let files = block_files();
    let send = TestSend::new();
    let mut h = ui_with(&files, Some("sender {file}"), Some(&send));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    let clamp = block_job(100.0, true)["setups"][0]["fixtures"].clone();
    let changed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures", "value": clamp }] }),
    );
    assert!(changed.is_some());
    h.run();
    click(&mut h, "Job");
    click(&mut h, SEND);
    click(&mut h, crate::export::RECALCULATE);
    assert!(files.written().is_empty(), "{:?}", files.written());
    assert!(send.started.borrow().is_empty());
    assert!(has_message(&h, code::EXPORT_LOCKED));
    assert!(h.state().send_ready().is_err());
}

/// D148: no registry command starts a program, so no MCP tool or control-channel request
/// (they run registry commands, or read the UI) can: the engine and the MCP server hold no
/// process start, no command is named for one, and in the shell only the two buttons (the
/// ribbon's and the Program's inspector's) call *Send to machine*, the control channel never.
/// *Send to machine* runs `job.run`, which writes a file and starts nothing.
#[test]
fn no_command_reaches_the_sender() {
    let registry = pathcraft_engine::Registry::new();
    for e in registry.entries() {
        let id = e.id.to_ascii_lowercase();
        assert!(
            !id.contains("send") && !id.contains("spawn") && !id.contains("launch"),
            "{id}"
        );
    }
    let action = crate::actions::action(SEND).unwrap();
    assert_eq!(action.commands, ["job.run"]);

    /// The `.rs` files under `dir`, with their text.
    fn sources(dir: &std::path::Path, out: &mut Vec<(PathBuf, String)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                out.push((p, text));
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for krate in ["engine", "mcp"] {
        let mut files = Vec::new();
        sources(&crates.join(krate).join("src"), &mut files);
        assert!(!files.is_empty(), "{krate}");
        for (p, text) in files {
            assert!(
                !text.contains("process::Command") && !text.contains("Command::new("),
                "{} starts a process",
                p.display()
            );
        }
    }
    let mut shell = Vec::new();
    sources(&crates.join("ui-egui").join("src"), &mut shell);
    let mut callers: Vec<String> = shell
        .iter()
        .filter(|(p, text)| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            !name.ends_with("tests.rs")
                && !name.ends_with("send.rs")
                && (text.contains(".send_to_machine()") || text.contains(".write_send("))
        })
        .map(|(p, _)| {
            p.strip_prefix(crates.join("ui-egui").join("src"))
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    callers.sort();
    assert_eq!(callers, ["editors/nodes.rs", "export.rs", "ribbon.rs"]);
}
