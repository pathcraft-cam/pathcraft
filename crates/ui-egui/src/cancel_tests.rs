//! UI tests of M2e.9 (`crate::busy`): the job tree's overlay while a long command runs, its
//! *Cancel*, a cancelled command applied as a cancellation, a cancel that comes too late, and
//! `part.import` (with `view.scene` after it) off the UI thread from every place the UI imports.
//! The deferred dispatcher of `busy_tests` stands for the app's worker.

use crate::Shell;
use crate::bottom_tests::Files;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::open;
use crate::busy::CANCEL;
use crate::busy::STOPPING;
use crate::busy_tests::Gate;
use crate::busy_tests::deferred;
use crate::busy_tests::deferred_ui;
use crate::busy_tests::disabled;
use crate::busy_tests::finish;
use crate::busy_tests::outcome;
use crate::busy_tests::press;
use crate::busy_tests::refused;
use crate::control::Controlled;
use crate::control::UiRequest;
use crate::harness::FakeDialog;
use crate::harness::Harness;
use crate::harness::Queryable;
use pathcraft_engine::code::CANCELLED;
use serde_json::json;
use std::time::Duration;

/// The info lines of the Messages tab that say what a cancel left.
fn cancel_notes(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state()
        .messages()
        .current()
        .iter()
        .filter(|m| m.code == CANCELLED)
        .map(|m| m.text.clone())
        .collect()
}

/// The overlay's line `label`: where it starts.
fn left_of(h: &Harness<'_, Shell>, label: &str) -> f32 {
    h.get_by_label(label).rect().left()
}

/// Calculate shows the overlay over the greyed job tree with what runs and for how long; its
/// Cancel stops the calculation: the overlay says it is stopping, the result is a cancellation
/// (no program, the calculation as before, an info line), and the shell is idle again.
#[test]
fn cancel_stops_a_calculation_and_changes_nothing() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    let job = h.state().job().cloned();
    press(&mut h, "Calculate all");
    assert!(h.state().busy());
    // The overlay: what runs, its time, and Cancel; the tree under it is greyed.
    h.get_by_label("Calculating toolpaths…");
    assert!(!disabled(&h, CANCEL));
    assert!(disabled(&h, "Operation op-1"));
    let (doing, time) = h.state().busy_lines().unwrap();
    assert_eq!(doing, "Calculating toolpaths…");
    assert!(time.ends_with(" s"), "{time}");
    // The strip says the same.
    assert_eq!(h.state().busy_status().unwrap(), format!("{doing} {time}"));
    // The overlay does not move while the seconds count (M2e.4's rule).
    let at = (left_of(&h, &doing), h.get_by_label(CANCEL).rect());
    for _ in 0..30 {
        h.step();
        assert_eq!((left_of(&h, &doing), h.get_by_label(CANCEL).rect()), at);
    }

    press(&mut h, CANCEL);
    assert_eq!(gate.0.borrow().cancels, ["job.run"]);
    assert!(h.state().busy());
    assert!(disabled(&h, CANCEL));
    let (_, time) = h.state().busy_lines().unwrap();
    assert!(time.starts_with("Stopping… "), "{time}");
    assert!(h.state().busy_status().unwrap().contains("Stopping…"));
    // A second cancel asks nothing more.
    assert!(!h.state_mut().cancel_long());

    assert_eq!(finish(&mut h, &gate), ["job.run"]);
    assert!(h.query_by_label("Calculating toolpaths…").is_none());
    assert!(h.query_by_label(CANCEL).is_none());
    assert!(h.state().program_files("top").is_empty());
    assert!(h.state().calculation("top").is_none());
    assert!(h.state().verdict("top").is_none());
    assert_eq!(h.state().job().cloned(), job);
    assert_eq!(
        cancel_notes(&h),
        ["Calculation cancelled: the program is as it was"]
    );
    // No error: a cancel is no problem.
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    let last = h.state().log().last().unwrap();
    assert_eq!(last.id, "job.run");
    assert_eq!(last.error.as_ref().map(|e| e.0.as_str()), Some(CANCELLED));
    assert!(!disabled(&h, "Calculate all"));
    assert!(!disabled(&h, "Operation op-1"));
    assert_eq!(refused(&h), 0);

    // It calculates normally afterwards.
    press(&mut h, "Calculate all");
    assert_eq!(finish(&mut h, &gate), ["job.run", "job.run"]);
    assert!(h.state().verdict("top").is_some());
}

/// Once a cancel is asked the overlay says only that the command is stopping: the oracle checks
/// the token too, so nothing says a cancel waits for the verification. The disabled *Cancel*
/// says why on hover ([`STOPPING`]), and `ui.state`'s `stopping` is the overlay's word.
#[test]
fn the_overlay_says_the_command_stops_at_its_next_checkpoint() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    assert_eq!(h.state().busy_stopping(), None);
    press(&mut h, CANCEL);
    assert_eq!(h.state().busy_stopping().as_deref(), Some("Stopping…"));
    let (_, time) = h.state().busy_lines().unwrap();
    assert!(time.starts_with("Stopping… "), "{time}");
    assert!(
        !time.contains("verification") && !time.contains("after"),
        "{time}"
    );
    assert!(STOPPING.contains("next checkpoint") && STOPPING.contains("verification too"));
    // The spinner keeps frames coming: step instead of waiting for the UI to settle.
    h.get_by_label(CANCEL).hover();
    h.run_steps(4);
    h.get_by_label(STOPPING);
    finish(&mut h, &gate);
    assert!(h.state().program_files("top").is_empty());
    assert_eq!(cancel_notes(&h).len(), 1);
}

/// A cancel that comes after the result is in changes nothing of it: it applies as on the
/// synchronous path, and the Messages tab says the cancel came too late.
#[test]
fn a_cancel_after_the_result_is_in_changes_nothing() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    gate.0.borrow_mut().too_late = true;
    press(&mut h, CANCEL);
    finish(&mut h, &gate);
    assert!(h.state().verdict("top").is_some());
    assert!(!h.state().program_files("top").is_empty());
    assert_eq!(
        cancel_notes(&h),
        ["Calculating toolpaths was done before it could stop; its result stands"]
    );
    let sync_files = block_files();
    let mut s = crate::bottom_tests::ui(&sync_files);
    open(&mut s, block_job(100.0, false));
    crate::bottom_tests::click(&mut s, "Calculate all");
    let (log, _, gcode, verdict) = outcome(h.state());
    let (sync_log, _, sync_gcode, sync_verdict) = outcome(s.state());
    assert_eq!((log, gcode, verdict), (sync_log, sync_gcode, sync_verdict));
}

/// A failing calculation cancelled while its failing program is loaded for the 3D view
/// (`sim.render_png`): the verification's failure stands, `sim.stock` does not start, and the
/// note says the view does not show it. A cancel too late for `job.run` stops what follows.
#[test]
fn a_cancel_in_a_chain_stops_what_follows() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, true));
    press(&mut h, "Calculate all");
    gate.release();
    h.step();
    assert_eq!(gate.started(), ["job.run", "sim.render_png"]);
    press(&mut h, CANCEL);
    assert_eq!(finish(&mut h, &gate), ["job.run", "sim.render_png"]);
    assert_eq!(
        h.state()
            .calculation("top")
            .and_then(|c| c.as_ref().err())
            .map(|e| e.0.as_str()),
        Some("verification_failed")
    );
    assert!(h.state().view().failed().is_none());
    let notes = cancel_notes(&h);
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("failed its verification, and the 3D view does not show"),
        "{notes:?}"
    );

    // Too late for job.run: its failure applies, sim.render_png does not start.
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, true));
    press(&mut h, "Calculate all");
    gate.0.borrow_mut().too_late = true;
    press(&mut h, CANCEL);
    assert_eq!(finish(&mut h, &gate), ["job.run"]);
    assert_eq!(
        h.state()
            .calculation("top")
            .and_then(|c| c.as_ref().err())
            .map(|e| e.0.as_str()),
        Some("verification_failed")
    );
    assert_eq!(cancel_notes(&h).len(), 1);
}

/// Export and playback, cancelled: nothing is written, no playback opens.
#[test]
fn cancelled_export_and_playback_leave_nothing() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    finish(&mut h, &gate);
    h.state_mut().panel.export_path = crate::abs!("/out/block.nc").into();
    h.state_mut().export();
    h.step();
    h.get_by_label("Exporting the program…");
    press(&mut h, CANCEL);
    finish(&mut h, &gate);
    assert!(files.written().is_empty());
    assert_eq!(
        cancel_notes(&h),
        ["Export of the program cancelled; nothing was written"]
    );
    h.state_mut().start_playback();
    h.step();
    h.get_by_label("Opening the playback…");
    press(&mut h, CANCEL);
    finish(&mut h, &gate);
    assert!(h.state().view().playback().is_none());
    assert_eq!(
        cancel_notes(&h).last().map(String::as_str),
        Some("Opening the playback cancelled")
    );
}

/// The shell over `files` with the deferred dispatcher and a fake dialog the test answers.
fn with_dialog(files: &Files) -> (Harness<'static, Shell>, Gate, FakeDialog) {
    let (d, gate) = deferred(files);
    let dialog = FakeDialog::default();
    let shell = Shell::new(Box::new(d)).with_dialog(Box::new(dialog.clone()));
    (
        crate::harness::harness_sized(shell, [1400.0, 1000.0]),
        gate,
        dialog,
    )
}

fn parts(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state()
        .job()
        .and_then(|j| j["parts"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|p| p["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// `part.import` runs off the UI thread from every place the UI imports: the start screen, the
/// ribbon, the 3D view's empty state and a drop. While it runs the overlay says so; once done
/// the part is in the job, as on the synchronous path.
#[test]
fn import_runs_off_the_ui_thread_from_every_entry_point() {
    let files = block_files();
    // The start screen: a new job named after the part, once the part was read.
    let (mut h, gate, dialog) = with_dialog(&files);
    dialog.pick(crate::abs!("/w/part.stl"));
    press(&mut h, "Import a part…");
    assert!(h.state().busy());
    assert!(h.state().job().is_none(), "no job before the part is read");
    h.get_by_label("Importing part part.stl…");
    assert_eq!(finish(&mut h, &gate), ["part.import"]);
    assert_eq!(parts(&h), ["part"]);
    assert_eq!(h.state().job().unwrap()["meta"]["name"], "part");
    let ran: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    assert!(
        ran.ends_with(&[
            "part.import",
            "job.new",
            "job.get",
            "job.edit",
            "job.get",
            "view.scene"
        ]),
        "{ran:?}"
    );

    // The ribbon's Import part… into the open job.
    press(&mut h, "Geometry");
    dialog.pick(crate::abs!("/w/part.stl"));
    press(&mut h, "Import part…");
    assert!(h.state().busy());
    assert_eq!(finish(&mut h, &gate), ["part.import", "part.import"]);
    assert_eq!(parts(&h), ["part", "part-2"]);

    // The 3D view's empty state, in a new job with no part.
    let (mut h, gate, dialog) = with_dialog(&files);
    press(&mut h, "Start a new job");
    dialog.pick(crate::abs!("/w/part.stl"));
    press(&mut h, crate::empty_state::IMPORT);
    assert!(h.state().busy());
    assert_eq!(finish(&mut h, &gate), ["part.import"]);
    assert_eq!(parts(&h), ["part"]);

    // Two parts dropped: one after the other, then the files the drop does not use.
    let (mut h, gate, _) = with_dialog(&files);
    for p in [
        crate::abs!("/w/part.stl"),
        crate::abs!("/w/part.stl"),
        crate::abs!("/w/notes.txt"),
    ] {
        h.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(crate::harness::Dropped(
                std::path::PathBuf::from(p),
            )));
    }
    h.step();
    assert!(h.state().busy());
    h.get_by_label("Importing part part.stl…");
    assert_eq!(finish(&mut h, &gate), ["part.import", "part.import"]);
    assert_eq!(parts(&h), ["part", "part-2"]);
    let lines = h.state().problem_lines().join("\n");
    assert!(
        lines.contains(".txt is not a file PathCraft reads"),
        "{lines}"
    );
}

/// A cancelled import changes nothing: no new job, no part; the drop's other parts are not
/// imported either, and the note names them.
#[test]
fn a_cancelled_import_changes_nothing() {
    let files = block_files();
    let (mut h, gate, _) = with_dialog(&files);
    for p in [crate::abs!("/w/part.stl"), crate::abs!("/w/part.stl")] {
        h.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(crate::harness::Dropped(
                std::path::PathBuf::from(p),
            )));
    }
    h.step();
    press(&mut h, CANCEL);
    assert_eq!(finish(&mut h, &gate), ["part.import"]);
    assert!(h.state().job().is_none());
    assert_eq!(
        cancel_notes(&h),
        ["Import of part.stl cancelled; the job is as it was; not imported either: part.stl"]
    );
    // Into an open job: the job stays as it was.
    open(&mut h, block_job(100.0, false));
    let job = h.state().job().cloned();
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(crate::harness::Dropped(
            std::path::PathBuf::from(crate::abs!("/w/part.stl")),
        )));
    h.step();
    press(&mut h, CANCEL);
    finish(&mut h, &gate);
    assert_eq!(h.state().job().cloned(), job);
}

/// `view.scene` after an import or an opened job runs as a long command too; cancelled, the
/// view says it was not loaded and does not ask again until something changes.
#[test]
fn the_view_loads_off_the_ui_thread_and_can_be_cancelled() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    gate.0.borrow_mut().quick.clear();
    let opened = h
        .state_mut()
        .edit("job.open", json!({ "job": block_job(100.0, false) }));
    assert!(opened.is_some());
    h.step();
    assert!(h.state().busy());
    // The panels drawn before the view show it from the next frame.
    h.step();
    h.get_by_label("Loading the 3D view…");
    assert_eq!(finish(&mut h, &gate), ["view.scene"]);
    assert!(h.state().view().pick_scene().is_some());

    // A change of the job reloads it; cancelled, it stays unloaded.
    h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "changed" }] }),
    );
    h.step();
    assert!(h.state().busy());
    h.step();
    press(&mut h, CANCEL);
    assert_eq!(finish(&mut h, &gate), ["view.scene", "view.scene"]);
    assert!(h.state().view().pick_scene().is_none());
    assert_eq!(
        cancel_notes(&h),
        [
            "Loading the 3D view cancelled: it shows nothing until the job or the selected \
             setup changes"
        ]
    );
    for _ in 0..5 {
        h.step();
    }
    assert!(!h.state().busy(), "the view does not ask again by itself");
}

/// Without a dispatcher that can cancel (the trait's defaults) nothing is ever busy, and there
/// is nothing to cancel.
#[test]
fn without_a_worker_there_is_nothing_to_cancel() {
    let files = block_files();
    let mut h = crate::bottom_tests::ui(&files);
    open(&mut h, block_job(100.0, false));
    assert!(!h.state().can_cancel_long());
    assert!(!h.state_mut().cancel_long());
    assert!(h.query_by_label(CANCEL).is_none());
}

/// The control channel's `ui.cancel` cancels the long command under way, ahead of the requests
/// that wait for it; the `command.run` that started it is answered with `cancelled`, and
/// `ui.state` says it is stopping.
#[test]
fn the_control_channel_cancels() {
    let files = block_files();
    let (d, gate) = deferred(&files);
    let (outbox, inbox) = crate::control::channel();
    let mut h = crate::harness::controlled(Controlled {
        shell: Shell::new(Box::new(d)),
        inbox: Some(inbox),
    });
    let wait = |rx: &std::sync::mpsc::Receiver<crate::control::Reply>| {
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    };
    let idle = outbox.submit(UiRequest::Cancel).unwrap();
    h.step();
    let idle = wait(&idle).unwrap();
    assert_eq!(idle["cancelling"], false);
    assert!(idle["command"].is_null());
    let opened = outbox
        .submit(UiRequest::CommandRun {
            id: "job.open".into(),
            params: json!({ "job": block_job(100.0, false) }),
        })
        .unwrap();
    h.step();
    wait(&opened).unwrap();
    let run = outbox
        .submit(UiRequest::CommandRun {
            id: "job.run".into(),
            params: json!({ "session": true }),
        })
        .unwrap();
    h.step();
    let held = outbox
        .submit(UiRequest::CommandRun {
            id: "job.get".into(),
            params: json!({}),
        })
        .unwrap();
    let cancel = outbox.submit(UiRequest::Cancel).unwrap();
    let state = outbox.submit(UiRequest::State).unwrap();
    h.step();
    let c = wait(&cancel).unwrap();
    assert_eq!(c["cancelling"], true);
    assert_eq!(c["command"], "job.run");
    assert!(held.try_recv().is_err());
    assert!(state.try_recv().is_err(), "ui.state waits behind job.get");
    assert_eq!(gate.0.borrow().cancels, ["job.run"]);
    gate.release();
    h.step();
    h.step();
    let e = wait(&run).unwrap_err();
    assert_eq!(e["code"], CANCELLED);
    assert!(wait(&held).is_ok());
    assert!(wait(&state).unwrap()["busy"].is_null());
}
