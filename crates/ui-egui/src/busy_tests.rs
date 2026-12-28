//! UI tests of M2e.8 (`crate::busy`): long commands through a dispatcher that finishes them on a
//! later frame, as the desktop app's worker does. Frames keep running while one runs, the
//! actions are disabled with the reason, the result is applied once and as the synchronous path
//! applies it, failures show as before, playback waits, and closing works.

use crate::Dispatch;
use crate::Shell;
use crate::Started;
use crate::bottom_tests::Files;
use crate::bottom_tests::block_files;
use crate::bottom_tests::block_job;
use crate::bottom_tests::click;
use crate::bottom_tests::dispatch;
use crate::bottom_tests::open;
use crate::control::Controlled;
use crate::control::UiRequest;
use crate::harness::EngineDispatch;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::messages::code;
use egui::Key;
use egui::Modifiers;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// What the test lets the deferred dispatcher do, and what it saw.
#[derive(Default)]
pub(crate) struct GateState {
    /// Long commands to finish on their next poll.
    pub release: usize,
    /// Every long command started, in order.
    pub started: Vec<String>,
    /// Commands invoked while a long one ran (none may be).
    pub invoked_while_running: Vec<String>,
    /// The next long command's result, in place of the engine's.
    pub fail_with: Option<CommandError>,
    /// Commands the shell asked to cancel, in order (M2e.9).
    pub cancels: Vec<String>,
    /// A cancel came too late: the command still finishes with its result.
    pub too_late: bool,
    /// Long commands the dispatcher runs at once (as the worker does within its grace).
    pub quick: Vec<&'static str>,
    /// What the pending command reports as its progress (M2l.3).
    pub progress: Option<pathcraft_engine::progress::Snapshot>,
}

#[derive(Clone, Default)]
pub(crate) struct Gate(pub Rc<RefCell<GateState>>);

impl Gate {
    pub fn release(&self) {
        self.0.borrow_mut().release += 1;
    }
    pub fn started(&self) -> Vec<String> {
        self.0.borrow().started.clone()
    }
}

/// The bare registry, whose long commands run when the test releases them: the shape of the
/// app's worker, without a thread. A cancelled one ends with `cancelled` on its release
/// without running, as the engine stops at its next checkpoint; `view.scene` runs at once
/// unless the test defers it.
pub(crate) struct Deferred {
    pub inner: EngineDispatch,
    pub gate: Gate,
    pub pending: Option<(String, Value)>,
    /// A cancel was asked for the pending command.
    pub cancelled: bool,
}

/// The deferred dispatcher over `files` and its gate.
pub(crate) fn deferred(files: &Files) -> (Deferred, Gate) {
    let gate = Gate::default();
    gate.0.borrow_mut().quick = vec!["view.scene"];
    let d = Deferred {
        inner: dispatch(files),
        gate: gate.clone(),
        pending: None,
        cancelled: false,
    };
    (d, gate)
}

impl Dispatch for Deferred {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        if self.pending.is_some() {
            self.gate
                .0
                .borrow_mut()
                .invoked_while_running
                .push(id.to_owned());
        }
        self.inner.invoke(id, params)
    }

    fn start(&mut self, id: &str, params: Value) -> Started {
        assert!(self.pending.is_none(), "{id} started while another ran");
        if self.gate.0.borrow().quick.contains(&id) {
            return Started::Done(self.inner.invoke(id, params));
        }
        self.gate.0.borrow_mut().started.push(id.to_owned());
        self.pending = Some((id.to_owned(), params));
        self.cancelled = false;
        Started::Running
    }

    fn can_cancel(&self) -> bool {
        true
    }

    fn cancel(&mut self) -> bool {
        let Some((id, _)) = &self.pending else {
            return false;
        };
        self.gate.0.borrow_mut().cancels.push(id.clone());
        self.cancelled = true;
        true
    }

    fn progress(&self) -> Option<pathcraft_engine::progress::Snapshot> {
        self.pending.as_ref()?;
        self.gate.0.borrow().progress.clone()
    }

    fn poll(&mut self) -> Option<Result<Value, CommandError>> {
        let mut g = self.gate.0.borrow_mut();
        if g.release == 0 {
            return None;
        }
        g.release -= 1;
        let fail = g.fail_with.take();
        let too_late = g.too_late;
        drop(g);
        let (id, params) = self.pending.take()?;
        if self.cancelled && !too_late {
            return Some(Err(CommandError::new(
                pathcraft_engine::code::CANCELLED,
                "the command was cancelled; it changed nothing and wrote nothing",
            )));
        }
        Some(match fail {
            Some(e) => Err(e),
            None => self.inner.invoke(&id, params),
        })
    }
}

/// The shell over `files` with the deferred dispatcher, a fake dialog, at 1400 × 1000.
pub(crate) fn deferred_ui(files: &Files) -> (Harness<'static, Shell>, Gate) {
    let (d, gate) = deferred(files);
    let shell =
        Shell::new(Box::new(d)).with_dialog(Box::new(crate::harness::FakeDialog::default()));
    (crate::harness::harness_sized(shell, [1400.0, 1000.0]), gate)
}

/// Clicks `label` and draws two frames (`click` of `bottom_tests` waits for the UI to settle,
/// which it does not while a long command runs: its time keeps frames coming).
pub(crate) fn press(h: &mut Harness<'_, Shell>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

pub(crate) fn disabled(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

/// The calls the shell refused while a long command ran (`command_running` in the Commands
/// tab): none but the test's own.
pub(crate) fn refused(h: &Harness<'_, Shell>) -> usize {
    h.state()
        .log()
        .iter()
        .filter(|r| {
            r.error
                .as_ref()
                .is_some_and(|e| e.0 == code::COMMAND_RUNNING)
        })
        .count()
}

/// Steps frames until the shell is idle, releasing each long command it starts; the commands it
/// started.
pub(crate) fn finish(h: &mut Harness<'_, Shell>, gate: &Gate) -> Vec<String> {
    for _ in 0..20 {
        if !h.state().busy() {
            break;
        }
        gate.release();
        h.step();
    }
    assert!(!h.state().busy(), "still busy");
    h.run();
    assert!(gate.0.borrow().invoked_while_running.is_empty());
    gate.started()
}

/// What a calculation leaves that a user sees: the Commands tab, the problems, the G-code, the
/// verdict.
pub(crate) type Outcome = (Vec<String>, Vec<String>, Vec<(u64, String)>, Option<String>);

pub(crate) fn outcome(shell: &Shell) -> Outcome {
    let log = shell
        .log()
        .iter()
        .map(|r| format!("{} {:?}", r.cli_line(), r.error))
        .collect();
    let files = shell
        .program_files("top")
        .into_iter()
        .map(|(t, s)| (t, s.to_owned()))
        .collect();
    let verdict = shell.verdict("top").map(|v| v.words());
    (log, shell.problem_lines(), files, verdict)
}

/// Calculate all on the deferred dispatcher: frames keep running, the strip says what runs,
/// every action that would run a command is disabled with the reason, nothing else reaches the
/// dispatcher; then the result is applied once, exactly as the synchronous path applies it.
#[test]
fn calculate_runs_while_frames_keep_drawing() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    let before = h.state().log().len();
    press(&mut h, "Calculate all");
    assert!(h.state().busy());
    assert_eq!(gate.started(), ["job.run"]);
    for _ in 0..10 {
        h.step();
    }
    assert!(h.state().busy());
    // Nothing logged yet: the entry comes with the result.
    assert_eq!(h.state().log().len(), before);
    let status = h.state().busy_status().unwrap();
    assert!(status.starts_with("Calculating toolpaths… "), "{status}");
    // The overlay over the job tree says the same.
    h.get_by_label("Calculating toolpaths…");
    // The actions wait, with the reason; the tabs do not.
    assert!(disabled(&h, "Calculate all"));
    // The program bar says what runs (M2g.10); nothing to play back yet.
    let bar = h.state().program_bar().unwrap();
    assert!(bar.state.starts_with("Calculating toolpaths… "), "{bar:?}");
    assert!(h.query_by_label("Simulate").is_none());
    press(&mut h, "Job");
    assert_eq!(h.state().ribbon_tab(), crate::RibbonTab::Job);
    assert!(disabled(&h, "Save as…"));
    assert!(disabled(&h, "New job"));
    press(&mut h, "Commands");
    assert_eq!(h.state().bottom_tab(), crate::BottomTab::Commands);
    // A shortcut that would run a command says why it did not.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.step();
    assert!(
        h.state()
            .problem_lines()
            .iter()
            .any(|l| l.contains("Undo did not run: PathCraft is calculating toolpaths")),
        "{:?}",
        h.state().problem_lines()
    );
    // The safety net: a call while busy runs nothing and says why.
    let e = h.state_mut().call("job.get", json!({})).unwrap_err();
    assert_eq!(e.code, code::COMMAND_RUNNING);
    assert!(gate.0.borrow().invoked_while_running.is_empty());

    assert_eq!(finish(&mut h, &gate), ["job.run"]);
    // Only the test's own call was refused.
    assert_eq!(refused(&h), 1);
    assert!(h.state().verdict("top").is_some());
    // Verified: the program bar offers Simulate, enabled again (M2g.10).
    assert!(!disabled(&h, "Simulate"));
    assert_eq!(
        h.state().log().iter().filter(|r| r.id == "job.run").count(),
        1,
        "applied once"
    );
    assert!(gate.0.borrow().invoked_while_running.is_empty());

    // The same job on the synchronous path: the same program, report and commands (but the
    // two refused calls above).
    let sync_files = block_files();
    let mut s = crate::bottom_tests::ui(&sync_files);
    open(&mut s, block_job(100.0, false));
    click(&mut s, "Calculate all");
    let (mut log, problems, gcode, verdict) = outcome(h.state());
    log.retain(|l| !l.contains(code::COMMAND_RUNNING));
    let (sync_log, sync_problems, sync_gcode, sync_verdict) = outcome(s.state());
    assert_eq!(log, sync_log);
    assert!(!gcode.is_empty());
    assert_eq!(gcode, sync_gcode);
    assert_eq!(verdict, sync_verdict);
    let undo = |p: &Vec<String>| -> Vec<String> {
        p.iter()
            .filter(|l| !l.contains(code::COMMAND_RUNNING) && !l.contains("did not run"))
            .cloned()
            .collect()
    };
    assert_eq!(undo(&problems), undo(&sync_problems));
}

/// A program the oracle fails: `job.run`, then `sim.render_png` and `sim.stock`, each started
/// when the one before is done, with the same findings and failing program as the synchronous
/// path.
#[test]
fn a_failing_calculation_chains_its_commands() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, true));
    press(&mut h, "Calculate all");
    assert_eq!(
        finish(&mut h, &gate),
        ["job.run", "sim.render_png", "sim.stock"]
    );
    let sync_files = block_files();
    let mut s = crate::bottom_tests::ui(&sync_files);
    open(&mut s, block_job(100.0, true));
    click(&mut s, "Calculate all");
    assert_eq!(outcome(h.state()), outcome(s.state()));
    let report = |sh: &Shell| sh.verify_report().map(|r| r.findings.clone());
    assert!(report(h.state()).is_some_and(|f| !f.is_empty()));
    assert_eq!(report(h.state()), report(s.state()));
    assert_eq!(
        h.state().view().failed().is_some(),
        s.state().view().failed().is_some()
    );
    assert!(h.state().view().failed().is_some());
    assert_eq!(refused(&h), 0);
}

/// An error, and a panic the front end's guard caught (`internal_panic`), show as on the
/// synchronous path: the Messages tab says it, the program is not shown, nothing is written.
#[test]
fn a_failure_or_caught_panic_shows_as_before() {
    for code in ["internal_panic", "io"] {
        let files = block_files();
        let (mut h, gate) = deferred_ui(&files);
        open(&mut h, block_job(100.0, false));
        gate.0.borrow_mut().fail_with = Some(CommandError::new(
            code,
            "PathCraft hit an internal error in job.run and stopped without writing output",
        ));
        press(&mut h, "Calculate all");
        finish(&mut h, &gate);
        let lines = h.state().problem_lines();
        assert!(
            lines.iter().any(|l| l.contains("stopped without writing")),
            "{lines:?}"
        );
        assert!(h.state().program_files("top").is_empty());
        assert_eq!(
            h.state().calculation("top").and_then(|c| c.as_ref().err()),
            Some(&(
                code.to_owned(),
                "PathCraft hit an internal error in job.run and stopped without writing output"
                    .to_owned()
            ))
        );
        assert!(files.written().is_empty());
        let last = h.state().log().iter().rfind(|r| r.id == "job.run").unwrap();
        assert_eq!(last.error.as_ref().map(|e| e.0.as_str()), Some(code));
    }
}

/// Playback's clock and stock wait while a long command runs: no `sim.advance` runs, the step
/// stays; it plays on once the command is done.
#[test]
fn playback_waits_while_a_command_runs() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    finish(&mut h, &gate);
    h.state_mut().start_playback();
    h.step();
    assert_eq!(finish(&mut h, &gate), ["job.run", "sim.stock"]);
    assert!(h.state().view().playback().is_some());
    h.state_mut()
        .view_mut()
        .playback_mut()
        .unwrap()
        .player
        .play();
    for _ in 0..3 {
        h.step();
    }
    // Export the program: a long command while playback plays.
    h.state_mut().panel.export_path = crate::abs!("/out/block.nc").into();
    h.state_mut().export();
    assert!(h.state().busy());
    let at = h.state().view().playback().unwrap().player.position();
    let advances = |h: &Harness<'_, Shell>| -> usize {
        h.state()
            .log()
            .iter()
            .filter(|r| r.id == "sim.advance")
            .map(|r| r.count)
            .sum()
    };
    let n = advances(&h);
    for _ in 0..10 {
        h.step();
    }
    assert_eq!(advances(&h), n);
    assert_eq!(h.state().view().playback().unwrap().player.position(), at);
    assert!(gate.0.borrow().invoked_while_running.is_empty());
    gate.release();
    h.step();
    assert!(!h.state().busy());
    assert_eq!(files.written(), [crate::abs!("/out/block.nc")]);
    for _ in 0..5 {
        h.step();
    }
    assert!(advances(&h) > n, "playback goes on after the export");
    assert_eq!(refused(&h), 0);
}

/// *Locate* on a finding opens the playback with a long `sim.stock`; once it is open, the seek
/// to the finding follows, as on the synchronous path.
#[test]
fn locate_seeks_once_the_playback_is_open() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    // The stock 10 mm longer than the part: facing leaves the strip beside it (a warning).
    open(&mut h, block_job(110.0, false));
    press(&mut h, "Calculate all");
    finish(&mut h, &gate);
    let report = h.state().verify_report().cloned().unwrap();
    let index = report
        .findings
        .iter()
        .position(|f| f.oracle && (f.gcode.is_some() || f.point.is_some()))
        .unwrap_or_else(|| panic!("{:#?}", report.findings));
    assert!(h.state_mut().locate(index));
    assert!(h.state().busy());
    assert!(h.state().view().playback().is_none());
    gate.release();
    h.step();
    assert!(!h.state().busy());
    let p = h.state().view().playback().unwrap();
    let step = match report.findings[index].gcode {
        Some(g) => p.data.step_of_line(g.file, g.line),
        None => p.data.steps(),
    };
    assert!(step > 0);
    assert_eq!(p.player.position(), step);
    assert_eq!(refused(&h), 0);
}

/// Closing the window while a long command runs: the unsaved-edits prompt shows, its Save waits
/// with the reason, Don't save closes at once; dropping the shell while busy is no problem.
#[test]
fn closing_while_busy() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    h.state_mut().edit(
        "job.edit",
        json!({ "patch": [{ "op": "replace", "path": "/meta/name", "value": "changed" }] }),
    );
    h.run();
    press(&mut h, "Calculate all");
    assert!(h.state().busy());
    if let Some(v) = h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
        v.events.push(egui::ViewportEvent::Close);
    }
    h.step();
    h.step();
    assert!(disabled(&h, crate::basics::SAVE_CHANGES));
    assert!(!disabled(&h, crate::basics::DONT_SAVE));
    h.get_by_label(crate::basics::DONT_SAVE).click();
    h.step();
    assert!(h.state().busy());
    assert!(gate.0.borrow().invoked_while_running.is_empty());
    assert_eq!(refused(&h), 0);
    drop(h);
}

/// Files dropped while a long command runs are opened once it is done.
#[test]
fn files_dropped_while_busy_wait() {
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    let parts = |h: &Harness<'_, Shell>| h.state().ws.job.as_ref().unwrap().ids("parts").len();
    let n = parts(&h);
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(crate::harness::Dropped(
            std::path::PathBuf::from(crate::abs!("/w/part.stl")),
        )));
    h.step();
    h.step();
    assert_eq!(parts(&h), n);
    assert!(gate.0.borrow().invoked_while_running.is_empty());
    finish(&mut h, &gate);
    h.step();
    h.run();
    assert_eq!(parts(&h), n + 1);
    assert_eq!(refused(&h), 0);
}

/// The control channel: `ui.state` answers while a long command runs, with `busy` and the open
/// job; a `command.run` waits until it is done, in order; a long `command.run` runs as the UI's
/// do and is answered once done.
#[test]
fn the_control_channel_waits_for_a_long_command() {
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
    let rx = outbox
        .submit(UiRequest::CommandRun {
            id: "job.open".into(),
            params: json!({ "job": block_job(100.0, false) }),
        })
        .unwrap();
    h.step();
    wait(&rx).unwrap();
    let state = outbox.submit(UiRequest::State).unwrap();
    h.step();
    let state = wait(&state).unwrap();
    assert_eq!(state["busy"], Value::Null);
    let job = state["open_job"].clone();
    assert!(job.is_object());

    let run = outbox
        .submit(UiRequest::CommandRun {
            id: "job.run".into(),
            params: json!({ "session": true }),
        })
        .unwrap();
    h.step();
    assert!(h.state().shell.busy());
    let state = outbox.submit(UiRequest::State).unwrap();
    let get = outbox
        .submit(UiRequest::CommandRun {
            id: "job.get".into(),
            params: json!({}),
        })
        .unwrap();
    let after = outbox.submit(UiRequest::State).unwrap();
    h.step();
    h.step();
    let busy = wait(&state).unwrap();
    assert_eq!(busy["busy"]["command"], "job.run");
    assert_eq!(
        busy["busy"]["doing"],
        "Running job.run for the control channel"
    );
    assert!(busy["busy"]["seconds"].as_f64().is_some());
    assert_eq!(busy["open_job"], job);
    // The command and the state after it wait.
    assert!(get.try_recv().is_err());
    assert!(after.try_recv().is_err());
    assert!(run.try_recv().is_err());
    assert_eq!(h.state().inbox.as_ref().unwrap().held(), 2);
    gate.release();
    h.step();
    let ran = wait(&run).unwrap();
    assert!(ran["value"]["files"].is_array(), "{ran}");
    assert_eq!(wait(&get).unwrap()["value"], job);
    assert_eq!(wait(&after).unwrap()["busy"], Value::Null);
    assert!(gate.0.borrow().invoked_while_running.is_empty());
    let ids: Vec<&str> = h
        .state()
        .shell
        .log()
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    let n = ids.len();
    // After `job.open` the window reads the job and its scene, as after the UI's own Open
    // (M2l.24).
    assert_eq!(
        &ids[n - 5..],
        ["job.open", "job.get", "view.scene", "job.run", "job.get"]
    );
}

/// Without a worker (the trait's defaults) a long command runs at once: the shell is never
/// busy, and the action is done in the frame it was clicked in.
#[test]
fn without_a_worker_nothing_waits() {
    let files = block_files();
    let mut h = crate::bottom_tests::ui(&files);
    open(&mut h, block_job(100.0, false));
    h.get_by_label("Calculate all").click();
    h.step();
    assert!(!h.state().busy());
    assert!(h.state().verdict("top").is_some());
}

/// M2l.3: once the running `job.run` reports its stage, the overlay names it with a progress
/// bar and the operations whose plans came from the cache, and the program bar and the status
/// bar name it too; before its first report they show what runs and its time alone.
#[test]
fn the_overlay_and_the_program_bar_name_the_stage() {
    use crate::busy::FROM_CACHE;
    use pathcraft_engine::progress::Snapshot;
    use pathcraft_engine::progress::Stage;
    let files = block_files();
    let (mut h, gate) = deferred_ui(&files);
    open(&mut h, block_job(100.0, false));
    press(&mut h, "Calculate all");
    assert!(h.state().busy());
    assert_eq!(h.state().busy_stage(), None);
    assert_eq!(h.state().program_bar().unwrap().progress, None);
    gate.0.borrow_mut().progress = Some(Snapshot {
        stage: Stage::Plan {
            k: 2,
            n: 3,
            name: "rough".to_owned(),
        },
        step: 1,
        steps: 5,
        cached: vec!["face".to_owned()],
    });
    h.step();
    h.step();
    let stage = h.state().busy_stage().unwrap();
    assert_eq!(stage.words, "Planning operation 2 of 3: rough");
    assert_eq!(stage.fraction, 0.2);
    let cached = format!("{FROM_CACHE}face");
    assert_eq!(stage.cached.as_deref(), Some(cached.as_str()));
    h.get_by_label("Planning operation 2 of 3: rough");
    h.get_by_label(&cached);
    let status = h.state().busy_status().unwrap();
    assert!(
        status.starts_with("Calculating toolpaths… ")
            && status.ends_with(" · Planning operation 2 of 3: rough"),
        "{status}"
    );
    let bar = h.state().program_bar().unwrap();
    assert_eq!(bar.progress, Some(0.2));
    assert_eq!(bar.state, status);

    gate.0.borrow_mut().progress = Some(Snapshot {
        stage: Stage::Verify,
        step: 4,
        steps: 5,
        cached: Vec::new(),
    });
    h.step();
    let stage = h.state().busy_stage().unwrap();
    assert_eq!(stage.words, "Verifying the G-code");
    assert_eq!(stage.cached, None);

    // Done: no stage is left over.
    gate.release();
    for _ in 0..4 {
        h.step();
    }
    assert!(!h.state().busy());
    assert_eq!(h.state().busy_stage(), None);
    assert_eq!(h.state().program_bar().unwrap().progress, None);
}
