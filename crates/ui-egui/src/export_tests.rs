//! UI tests of M2b.23 (UX-16, D61): the toast after an export with *Show folder*, *Calculate*
//! beside every export reason a calculation clears, and the "Program out of date –
//! recalculate?" prompt.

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

/// The toast after an export names every file written (one per tool for a split job) and the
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
    click(&mut h, "Export");
    assert!(h.state().export_toast().is_none());
    pick_file(&mut h, "Export G-code…", "/out/block.nc");
    assert_eq!(files.written(), ["/out/block.T1.nc", "/out/block.T2.nc"]);
    let t = h.state().export_toast().cloned().unwrap();
    assert_eq!(t.title(), "Exported setup top: 2 files, one per tool");
    h.get_by_label(&t.title());
    let paths: Vec<&str> = t.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["/out/block.T1.nc", "/out/block.T2.nc"]);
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
    h.get_by_label("in /out");
    assert_eq!(t.folder().as_deref(), Some("/out"));

    // Show folder: the file manager shows /out, no command runs, the toast goes.
    let from = h.state().log().len();
    click(&mut h, SHOW_FOLDER);
    assert_eq!(*folders.shown.borrow(), ["/out"]);
    assert_eq!(h.state().log().len(), from, "Show folder runs no command");
    assert!(h.state().export_toast().is_none());
    assert!(h.query_by_label(SHOW_FOLDER).is_none());

    // A file manager that fails: an error of the export, nothing else changes.
    pick_file(&mut h, "Export G-code…", "/out/block.nc");
    h.get_by_label("Exported setup top: 2 files, one per tool");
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
    pick_file(&mut h, "Export G-code…", "/out/block.nc");
    click(&mut h, DISMISS);
    assert!(h.state().export_toast().is_none());

    // One file: said so. Without a file manager, Show folder is disabled.
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    click(&mut h, "Export");
    pick_file(&mut h, "Export G-code…", "/out/one.nc");
    h.get_by_label("Exported setup top: 1 file");
    assert!(h.get_by_label(SHOW_FOLDER).accesskit_node().is_disabled());
}

/// *Calculate* sits beside every export reason a calculation clears (not calculated yet, out
/// of date): in the status bar, in the Export tab (*Calculate setup*) and in the program node
/// (*Calculate program*); each calculates the setup with `job.run` as *Calculate setup* does.
/// A reason a calculation does not clear (a failed verification, no job) has none.
#[test]
fn calculate_sits_beside_every_reason_a_calculation_clears() {
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    // No job: no Calculate.
    assert!(h.query_by_label(crate::status_bar::CALCULATE).is_none());
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Export");
    click(&mut h, "Program of top");
    let beside = |h: &Harness<'_, Shell>| {
        [
            crate::status_bar::CALCULATE,
            "Calculate setup",
            crate::editors::CALCULATE_PROGRAM,
        ]
        .map(|l| h.query_by_label(l).is_some())
    };
    assert_eq!(
        h.state().export_block(),
        Some(ExportBlock::Locked {
            why: "setup top is not calculated yet".into(),
            calculate: true
        })
    );
    assert_eq!(beside(&h), [true; 3]);
    h.get_by_label("Export is locked: setup top is not calculated yet");

    // The status bar's.
    let from = h.state().log().len();
    click(&mut h, crate::status_bar::CALCULATE);
    assert_eq!(commands(&h, from), ["job.run"]);
    assert_eq!(h.state().export_block(), None);
    assert_eq!(beside(&h), [false; 3]);

    // Out of date: the Export tab's.
    change_feed(&mut h, 1000);
    let why = "1 of 1 operations of setup top are out of date";
    assert_eq!(
        h.state().export_block(),
        Some(ExportBlock::OutOfDate(why.into()))
    );
    assert_eq!(beside(&h), [true; 3]);
    assert_eq!(
        h.get_all_by_label(&format!("Export asks to recalculate: {why}"))
            .count(),
        3,
        "the status bar, the Export tab and the program node"
    );
    let from = h.state().log().len();
    click(&mut h, "Calculate setup");
    assert_eq!(commands(&h, from), ["job.run"]);
    assert_eq!(h.state().export_block(), None);

    // Out of date again: the program node's.
    change_feed(&mut h, 900);
    let from = h.state().log().len();
    click(&mut h, crate::editors::CALCULATE_PROGRAM);
    assert_eq!(commands(&h, from), ["job.run"]);
    assert_eq!(h.state().export_block(), None);

    // A failed verification locks export, and calculating the same job again does not clear
    // it: no Calculate beside it.
    let files = block_files();
    let mut h = ui_with(&files, None, None);
    open(&mut h, block_job(100.0, true));
    click(&mut h, "Export");
    click(&mut h, "Calculate");
    let lock = h.state().export_lock().unwrap();
    assert!(lock.starts_with("setup top failed with "), "{lock}");
    assert!(matches!(
        h.state().export_block(),
        Some(ExportBlock::Locked {
            calculate: false,
            ..
        })
    ));
    assert!(h.query_by_label(crate::status_bar::CALCULATE).is_none());
    assert!(h.query_by_label("Calculate setup").is_none());
}

/// D61: exporting a program out of date asks "Program out of date – recalculate?". *Cancel*
/// exports nothing and runs nothing; *Recalculate* calculates the setup and then exports the
/// newly verified program, byte for byte the one the G-code tab shows. The program node's
/// *Export program…* asks the same, then the save dialog picks the file.
#[test]
fn exporting_a_program_out_of_date_asks_to_recalculate() {
    let files = block_files();
    let dialog = FakeDialog::default();
    let mut h = ui_with(&files, None, Some(&dialog));
    open(&mut h, block_job(100.0, false));
    click(&mut h, "Calculate all");
    change_feed(&mut h, 1000);
    click(&mut h, "Export");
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
    assert_eq!(ask.why, "1 of 1 operations of setup top are out of date");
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
    dialog.pick("/out/block.nc");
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
            json!({ "session": true, "setup": "top", "output": "/out/block.nc" }),
        ]
    );
    assert_eq!(h.state().export_block(), None);
    let shown = h.state().program_files("top");
    assert_eq!(shown.len(), 1);
    assert_eq!(
        files.get("/out/block.nc").unwrap(),
        shown[0].1.as_bytes(),
        "the newly verified program"
    );
    assert!(shown[0].1.contains("F1000"), "the recalculated feed");
    assert!(h.state().export_toast().is_some());

    // The program node's Export program…: the prompt, then the save dialog.
    change_feed(&mut h, 900);
    click(&mut h, "Program of top");
    click(&mut h, crate::editors::EXPORT_PROGRAM);
    assert_eq!(
        h.state().recalculate_prompt().map(|a| a.via.clone()),
        Some(crate::export::Via::Dialog)
    );
    assert_eq!(
        dialog.asked.borrow().len(),
        1,
        "no dialog before the answer"
    );
    dialog.pick("/out/node.nc");
    click(&mut h, RECALCULATE);
    assert_eq!(dialog.asked.borrow().len(), 2);
    let shown = h.state().program_files("top");
    assert_eq!(files.get("/out/node.nc").unwrap(), shown[0].1.as_bytes());
    assert!(shown[0].1.contains("F900"));
}

/// D61: a recalculation that fails verification exports nothing and says why, in the Messages
/// tab and the Export tab; the failed program locks export (D57).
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
    click(&mut h, "Export");
    pick_file(&mut h, "Export G-code…", "/out/block.nc");
    click(&mut h, RECALCULATE);
    assert!(files.written().is_empty(), "nothing was exported");
    assert!(
        !h.state()
            .log()
            .iter()
            .any(|r| r.params.get("output").is_some())
    );
    let lock = h.state().export_lock().unwrap();
    assert!(lock.starts_with("setup top failed with "), "{lock}");
    let why = format!("Export locked after recalculating: {lock}; nothing was exported");
    assert_eq!(h.state().panel.last_export, Some(Err(why.clone())));
    assert!(has_message(&h, crate::messages::code::EXPORT_LOCKED));
    assert!(h.state().problem_lines().iter().any(|l| l.contains(&why)));
    h.get_by_label(&why);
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
    click(&mut h, "Export");
    click(&mut h, "Export G-code…");
    let ask = h.state().recalculate_prompt().cloned().unwrap();
    assert_eq!(ask.setup, "top");
    assert!(files.written().is_empty(), "nothing before the answer");
    dialog.pick("/out/block.nc");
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
            json!({ "session": true, "setup": "top", "output": "/out/block.nc" }),
        ]
    );
    // One tool left: one file, the newly verified program, without T2's lines.
    assert_eq!(files.written(), ["/out/block.nc"]);
    let shown = h.state().program_files("top");
    assert_eq!(shown.len(), 1);
    let written = String::from_utf8(files.get("/out/block.nc").unwrap()).unwrap();
    assert_eq!(written, shown[0].1, "the program the oracle verified");
    assert!(!written.contains("T2"), "{written}");
    assert!(written.lines().count() < before.iter().map(|t| t.lines().count()).sum());
    assert_eq!(h.state().export_block(), None);

    // Switched on again: out of date, asked again, both tools written.
    click(&mut h, "Switch on operation op-2");
    click(&mut h, "Export G-code…");
    assert!(h.state().recalculate_prompt().is_some());
    dialog.pick("/out/again.nc");
    click(&mut h, RECALCULATE);
    assert_eq!(
        files.written(),
        ["/out/again.T1.nc", "/out/again.T2.nc", "/out/block.nc"]
    );
}
