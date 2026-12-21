//! UI tests of M2b.23 (UX-16, D61): the toast after an export with *Show folder*, the export
//! reason said where its state lives (the status bar and the program node, D62), and the
//! "Program out of date – recalculate?" prompt.

use crate::Shell;
use crate::bottom_tests::Files;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::dispatch;
use crate::bottom_tests::open;
use crate::export::CANCEL;
use crate::export::DISMISS;
use crate::export::QUESTION;
use crate::export::RECALCULATE;
use crate::export::SHOW_FOLDER;
use crate::harness::FakeDialog;
use crate::harness::FakeFolders;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::pick_file;
use crate::status_bar::ExportBlock;
use serde_json::Value;
use serde_json::json;

/// The shell over `files`, with a fake file manager and a fake file dialog when given.
fn ui_with(
    files: &Files,
    folders: Option<&FakeFolders>,
    dialog: Option<&FakeDialog>,
) -> Harness<'static, Shell> {
    let mut shell = Shell::new(Box::new(dispatch(files)));
    if let Some(f) = folders {
        shell = shell.with_file_manager(Box::new(f.clone()));
    }
    if let Some(d) = dialog {
        shell = shell.with_dialog(Box::new(d.clone()));
    }
    crate::harness::harness_sized(shell, [1400.0, 1000.0])
}

/// The block job with a second tool and a second facing pass with it: two files, one per tool.
fn two_tool_job() -> Value {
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

/// The two-tool job and a third facing pass with the first tool again: three files, in the
/// order to run them, the first tool's twice.
fn back_to_the_first_tool_job() -> Value {
    let mut job = two_tool_job();
    let mut op = job["setups"][0]["operations"][0].clone();
    op["id"] = json!("op-3");
    job["setups"][0]["operations"]
        .as_array_mut()
        .unwrap()
        .push(op);
    job
}

/// The G-code tabs and the program node name each file of `names` as `job.run` does, with its
/// lines; returns each file's line count.
fn files_are_shown_as(h: &mut Harness<'_, Shell>, names: &[&str]) -> Vec<usize> {
    assert_eq!(h.state().program_file_names("top"), names);
    let lines: Vec<usize> = h
        .state()
        .program_files("top")
        .iter()
        .map(|(_, text)| text.lines().count())
        .collect();
    assert_eq!(lines.len(), names.len());
    click(h, "G-code");
    for (name, n) in names.iter().zip(&lines) {
        h.get_by_label(&format!("{name} ({n} lines)"));
    }
    click(h, "Program of top");
    for (name, n) in names.iter().zip(&lines) {
        h.get_by_label(&format!("{name}: {n} lines"));
    }
    lines
}

/// A job that comes back to its first tool posts a file per tool change (T1, T2, T1). The UI
/// names each as `job.run` writes it, `1.T1`, `2.T2`, `3.T1`: three G-code tabs and three
/// program node rows, none two of the same name, and the export toast lists the three paths
/// written, each with the tool it runs with.
#[test]
fn a_job_that_comes_back_to_a_tool_shows_and_exports_each_file_by_its_own_name() {
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, back_to_the_first_tool_job());
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().export_block(),
        None,
        "{:?}",
        h.state().problem_lines()
    );
    let lines = files_are_shown_as(&mut h, &["1.T1", "2.T2", "3.T1"]);
    // No tab or row by T number alone, which two files would share.
    for (tool, n) in ["T1", "T2", "T1"].iter().zip(&lines) {
        assert!(h.query_by_label(&format!("{tool} ({n} lines)")).is_none());
        assert!(h.query_by_label(&format!("{tool}: {n} lines")).is_none());
    }

    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    let paths = [
        crate::abs!("/out/block.1.T1.nc"),
        crate::abs!("/out/block.2.T2.nc"),
        crate::abs!("/out/block.3.T1.nc"),
    ];
    assert_eq!(files.written(), paths);
    let t = h.state().export_toast().cloned().unwrap();
    assert_eq!(
        t.title(),
        "Exported the program: 3 files, one per tool change, in the order to run them"
    );
    h.get_by_label(&t.title());
    let written: Vec<&str> = t.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(written, paths);
    let names: Vec<&str> = t.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["1.T1", "2.T2", "3.T1"]);
    for ((f, tool), n) in t.files.iter().zip(["1", "2", "1"]).zip(&lines) {
        assert_eq!(f.tool, tool);
        assert_eq!(f.lines, *n as u64);
        let text = String::from_utf8(files.get(&f.path).unwrap()).unwrap();
        assert_eq!(text.lines().count(), *n, "{}", f.path);
        let line = format!("{}: T{tool}, {n} lines", crate::files::file_name(&f.path));
        assert_eq!(f.line(), line);
        h.get_by_label(&line);
    }
}

/// A job whose tools each have one file keeps their names by T number alone: tabs `T1` and
/// `T2`, files `block.T1.nc` and `block.T2.nc`.
#[test]
fn a_two_tool_job_keeps_its_files_named_t1_and_t2() {
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, two_tool_job());
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().export_block(),
        None,
        "{:?}",
        h.state().problem_lines()
    );
    files_are_shown_as(&mut h, &["T1", "T2"]);
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    assert_eq!(
        files.written(),
        [
            crate::abs!("/out/block.T1.nc"),
            crate::abs!("/out/block.T2.nc")
        ]
    );
    let t = h.state().export_toast().cloned().unwrap();
    let names: Vec<&str> = t.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["T1", "T2"]);
}

/// An edit through the session: the facing pass's cut feed. The setup's program is out of
/// date.
fn change_feed(h: &mut Harness<'_, Shell>, feed: u32) {
    let changed = h.state_mut().edit(
        "op.update",
        json!({ "id": "op-1", "changes": { "feeds": { "cut": feed } } }),
    );
    assert!(changed.is_some(), "{:?}", h.state().problem_lines());
    h.run();
}

fn commands(h: &Harness<'_, Shell>, from: usize) -> Vec<String> {
    h.state().log()[from..]
        .iter()
        .map(|r| r.id.clone())
        .filter(|id| !crate::actions::READS.contains(&id.as_str()))
        .collect()
}

fn has_message(h: &Harness<'_, Shell>, code: &str) -> bool {
    h.state()
        .messages()
        .current()
        .iter()
        .any(|m| m.code == code)
}

/// The toast after an export names every file written (one per tool change for a split job) and the
/// folder they are in; *Show folder* asks the file manager for that folder and runs no command.
/// Without a file manager the button is disabled with the reason; a file manager that fails is
/// an error in the Messages tab, and the files stay written.
#[test]
fn the_toast_names_the_files_written_and_shows_their_folder() {
    let files = block_files();
    let folders = FakeFolders::default();
    let mut h = ui_with(&files, Some(&folders), None);
    open(&mut h, two_tool_job());
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().export_block(),
        None,
        "{:?}",
        h.state().problem_lines()
    );
    assert!(h.state().export_toast().is_none());
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    assert_eq!(
        files.written(),
        [
            crate::abs!("/out/block.T1.nc"),
            crate::abs!("/out/block.T2.nc")
        ]
    );
    let t = h.state().export_toast().cloned().unwrap();
    assert_eq!(
        t.title(),
        "Exported the program: 2 files, one per tool change, in the order to run them"
    );
    h.get_by_label(&t.title());
    let paths: Vec<&str> = t.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            crate::abs!("/out/block.T1.nc"),
            crate::abs!("/out/block.T2.nc")
        ]
    );
    for (f, tool) in t.files.iter().zip(["1", "2"]) {
        assert_eq!(f.tool, tool);
        let text = String::from_utf8(files.get(&f.path).unwrap()).unwrap();
        assert_eq!(f.lines, text.lines().count() as u64);
        let line = format!(
            "{}: T{tool}, {} lines",
            crate::files::file_name(&f.path),
            f.lines
        );
        assert_eq!(f.line(), line);
        h.get_by_label(&line);
    }
    h.get_by_label(&format!("in {}/out", crate::harness::DRIVE));
    assert_eq!(t.folder().as_deref(), Some(crate::abs!("/out")));

    // Show folder: the file manager shows /out, no command runs, the toast goes.
    let from = h.state().log().len();
    click(&mut h, SHOW_FOLDER);
    assert_eq!(*folders.shown.borrow(), [crate::abs!("/out")]);
    assert_eq!(h.state().log().len(), from, "Show folder runs no command");
    assert!(h.state().export_toast().is_none());
    assert!(h.query_by_label(SHOW_FOLDER).is_none());

    // A file manager that fails: an error of the export, nothing else changes.
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    h.get_by_label(&t.title());
    *folders.fail.borrow_mut() = Some("no file manager answered".to_owned());
    click(&mut h, SHOW_FOLDER);
    assert!(has_message(&h, crate::messages::code::SHOW_FOLDER_FAILED));
    assert!(
        h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("/out: the folder cannot be shown: no file manager answered"))
    );
    assert_eq!(files.written().len(), 2);

    // Dismiss closes it.
    h.state_mut().clear_messages();
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    click(&mut h, DISMISS);
    assert!(h.state().export_toast().is_none());

    // One file: said so. Without a file manager, Show folder is disabled.
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/one.nc"));
    h.get_by_label("Exported the program: 1 file");
    assert!(h.get_by_label(SHOW_FOLDER).accesskit_node().is_disabled());
}

/// The export state's reason is the program bar's and the program node's (D62, M2g.10): the
/// program node says it in its inspector, the program bar in its state and in its *Export
/// G-code…*'s tooltip, the status bar not at all; no area but the program bar calculates
/// (M2f.4), so no *Calculate* stands beside a reason in the inspector.
#[test]
fn the_export_reason_is_said_where_its_state_lives() {
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Program of top");
    assert_eq!(
        h.state().export_block(),
        Some(ExportBlock::Locked {
            why: "the program is not calculated yet".into(),
            calculate: true
        })
    );
    h.get_by_label("Export is locked: the program is not calculated yet");
    assert!(
        h.query_by_label("Export locked: the program is not calculated yet")
            .is_none()
    );
    // The program bar: not calculated, its Calculate and no Export yet.
    h.get_by_label("Not calculated: 1 operation");
    assert!(h.query_by_label("Export G-code…").is_none());
    for gone in [
        "Calculate",
        "Calculate setup",
        "Calculate program",
        "Export program…",
    ] {
        assert!(h.query_by_label(gone).is_none(), "{gone}");
    }

    // Calculated, then out of date: the reason in the program node, the bar's state beside
    // its Calculate and Export.
    click(&mut h, "Calculate all");
    assert_eq!(h.state().export_block(), None);
    h.get_by_label("Ready: verified");
    h.get_by_label("Verified: passed");
    // A feed changes no facing pass's plan (M2g.3): the program is to verify.
    change_feed(&mut h, 1000);
    let why = "the job changed since the program was calculated";
    assert_eq!(
        h.state().export_block(),
        Some(ExportBlock::OutOfDate(why.into()))
    );
    click(&mut h, "Program of top");
    assert_eq!(
        h.get_all_by_label(&format!("Export asks to recalculate: {why}"))
            .count(),
        1,
        "the program node"
    );
    h.get_by_label("To verify: post and verify it again");
    h.get_by_label("Export G-code…");
}

/// D61: exporting a program out of date asks "Program out of date – recalculate?". *Cancel*
/// exports nothing and runs nothing; *Recalculate* calculates the setup and then exports the
/// newly verified program, byte for byte the one the G-code tab shows.
#[test]
fn exporting_a_program_out_of_date_asks_to_recalculate() {
    let files = block_files();
    let dialog = FakeDialog::default();
    let mut h = ui_with(&files, None, Some(&dialog));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    change_feed(&mut h, 1000);
    // Out of date does not lock export (D61): the button is enabled.
    assert_eq!(h.state().export_lock(), None);
    assert!(
        !h.get_by_label("Export G-code…")
            .accesskit_node()
            .is_disabled()
    );

    // Cancel: nothing runs, nothing is written, the dialog is not asked.
    let from = h.state().log().len();
    click(&mut h, "Export G-code…");
    let ask = h.state().recalculate_prompt().cloned().unwrap();
    assert_eq!(ask.setup, "top");
    assert_eq!(ask.why, "the job changed since the program was calculated");
    assert_eq!(ask.via, crate::export::Via::Dialog);
    h.get_by_label(QUESTION);
    click(&mut h, CANCEL);
    assert!(h.state().recalculate_prompt().is_none());
    assert!(h.query_by_label(QUESTION).is_none());
    assert_eq!(commands(&h, from), Vec::<String>::new());
    assert!(files.written().is_empty());
    assert!(h.state().export_toast().is_none());
    assert!(dialog.asked.borrow().is_empty());

    // Recalculate: job.run calculates the setup, the dialog picks the file, then job.run with
    // the output writes it.
    click(&mut h, "Export G-code…");
    dialog.pick(crate::abs!("/out/block.nc"));
    click(&mut h, RECALCULATE);
    assert!(h.state().recalculate_prompt().is_none());
    let runs: Vec<Value> = h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.run")
        .map(|r| r.params.clone())
        .collect();
    assert_eq!(
        runs,
        [
            json!({ "session": true, "setup": "top" }),
            json!({ "session": true, "setup": "top", "output": crate::abs!("/out/block.nc") }),
        ]
    );
    assert_eq!(h.state().export_block(), None);
    let shown = h.state().program_files("top");
    assert_eq!(shown.len(), 1);
    assert_eq!(
        files.get(crate::abs!("/out/block.nc")).unwrap(),
        shown[0].1.as_bytes(),
        "the newly verified program"
    );
    assert!(shown[0].1.contains("F1000"), "the recalculated feed");
    assert!(h.state().export_toast().is_some());
}

/// D61: a recalculation that fails verification exports nothing and says why in the Messages
/// tab; the failed program locks export (D57).
#[test]
fn a_failing_recalculation_exports_nothing_and_says_why() {
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    // A clamp in the facing passes' way: the program is out of date, and would gouge it.
    let clamp = block_job(100.0, true)["setups"][0]["fixtures"].clone();
    let changed = h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "add", "path": "/setups/0/fixtures", "value": clamp }] }),
    );
    assert!(changed.is_some());
    h.run();
    assert!(matches!(
        h.state().export_block(),
        Some(ExportBlock::OutOfDate(_))
    ));
    pick_file(&mut h, "Export G-code…", crate::abs!("/out/block.nc"));
    click(&mut h, RECALCULATE);
    assert!(files.written().is_empty(), "nothing was exported");
    assert!(
        !h.state()
            .log()
            .iter()
            .any(|r| r.params.get("output").is_some())
    );
    let lock = h.state().export_lock().unwrap();
    assert!(lock.starts_with("the program failed with "), "{lock}");
    let why = format!("Export locked after recalculating: {lock}; nothing was exported");
    assert_eq!(h.state().panel.last_export, Some(Err(why.clone())));
    assert!(has_message(&h, crate::messages::code::EXPORT_LOCKED));
    assert!(h.state().problem_lines().iter().any(|l| l.contains(&why)));
    assert!(h.state().export_toast().is_none());
}

/// M2d.4: an operation switched off in the job tree makes its setup's program out of date, so
/// export asks to recalculate first (D61) and never writes the program calculated with it: after
/// *Recalculate* the file written is the program the oracle verified without the operation, its
/// tool's file and lines gone. Switched on again, the next export asks again and writes both.
#[test]
fn a_switched_off_operation_is_left_out_of_the_exported_program() {
    let files = block_files();
    let dialog = FakeDialog::default();
    let mut h = ui_with(&files, None, Some(&dialog));
    open(&mut h, two_tool_job());
    click(&mut h, "Calculate all");
    assert_eq!(h.state().export_block(), None);
    let before: Vec<String> = h
        .state()
        .program_files("top")
        .into_iter()
        .map(|(_, t)| t.to_owned())
        .collect();
    assert_eq!(before.len(), 2, "one file per tool");
    assert!(before[1].contains("T2"), "{}", before[1]);

    let from = h.state().log().len();
    click(&mut h, "Switch off operation op-2");
    assert_eq!(
        commands(&h, from),
        ["op.update"],
        "no calculation, no export"
    );
    assert!(matches!(
        h.state().export_block(),
        Some(ExportBlock::OutOfDate(_))
    ));
    click(&mut h, "Export G-code…");
    let ask = h.state().recalculate_prompt().cloned().unwrap();
    assert_eq!(ask.setup, "top");
    assert!(files.written().is_empty(), "nothing before the answer");
    dialog.pick(crate::abs!("/out/block.nc"));
    click(&mut h, RECALCULATE);
    let runs: Vec<Value> = h.state().log()[from..]
        .iter()
        .filter(|r| r.id == "job.run")
        .map(|r| r.params.clone())
        .collect();
    assert_eq!(
        runs,
        [
            json!({ "session": true, "setup": "top" }),
            json!({ "session": true, "setup": "top", "output": crate::abs!("/out/block.nc") }),
        ]
    );
    // One tool left: one file, the newly verified program, without T2's lines.
    assert_eq!(files.written(), [crate::abs!("/out/block.nc")]);
    let shown = h.state().program_files("top");
    assert_eq!(shown.len(), 1);
    let written = String::from_utf8(files.get(crate::abs!("/out/block.nc")).unwrap()).unwrap();
    assert_eq!(written, shown[0].1, "the program the oracle verified");
    assert!(!written.contains("T2"), "{written}");
    assert!(written.lines().count() < before.iter().map(|t| t.lines().count()).sum());
    assert_eq!(h.state().export_block(), None);

    // Switched on again: out of date, asked again, both tools written.
    click(&mut h, "Switch on operation op-2");
    click(&mut h, "Export G-code…");
    assert!(h.state().recalculate_prompt().is_some());
    dialog.pick(crate::abs!("/out/again.nc"));
    click(&mut h, RECALCULATE);
    assert_eq!(
        files.written(),
        [
            crate::abs!("/out/again.T1.nc"),
            crate::abs!("/out/again.T2.nc"),
            crate::abs!("/out/block.nc")
        ]
    );
}
