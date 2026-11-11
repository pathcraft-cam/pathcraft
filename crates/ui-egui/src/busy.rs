//! Long commands off the UI thread (M2e.8, the owner's request of 2026-11-11).
//!
//! `job.run` (Calculate, Export), the `sim.render_png` and `sim.stock` Calculate runs after a
//! verification failure, and the `sim.stock` that opens a playback ([`LONG`]) take from a few
//! milliseconds to most of a minute (`job.run` on `17-hemisphere-r25`: about 44 s in a release
//! build). The shell starts them with [`Dispatch::start`](crate::Dispatch::start): the desktop
//! app's worker thread runs them while frames keep drawing, and the shell takes the result with
//! [`Dispatch::poll`](crate::Dispatch::poll) at the start of a frame. A dispatcher without a
//! worker (the tests, the trait's defaults) runs them at once, and the result is applied within
//! the same call, as before. Either way one function applies it ([`Shell::resume`]), so the
//! program, the report, the messages and the Commands tab are the same.
//!
//! An action that runs commands one after another is a [`Task`], and each result says what
//! runs next ([`Next`]): Calculate runs `job.run` for each setup and, after
//! `verification_failed`, `sim.render_png` and `sim.stock`; *Recalculate* the calculation, then
//! the export; *Locate* opens the playback, then seeks to the finding.
//!
//! **While one runs** ([`Shell::busy`]) no other command runs, since the dispatcher would make
//! the window wait for the long one:
//! - the regions with actions are disabled, with the running command as the reason in their
//!   tooltips ([`Shell::busy_region`], [`reason`]): the ribbon's groups and the strip's
//!   *Calculate all*, the job tree, the inspector, the Verify and Messages tabs, the canvas's
//!   buttons and *Simulate*. The strip shows what runs and for how long ([`Shell::busy_status`]).
//! - Frames keep drawing; the camera, the tabs, the panels, the G-code and the Commands stay
//!   live. Playback's clock waits, and the 3D view reloads once the command is done.
//! - A shortcut that would run a command says why it did not (`command_running`); files
//!   dropped meanwhile are opened once it is done; the unsaved-edits prompt saves once it is
//!   done (closing without saving works at once).
//! - [`Shell::call`] runs nothing and returns `command_running` ([`Shell::refusal`]): the safety
//!   net under all of these.
//! - The control channel holds `command.run` (and whatever came after it) until the command is
//!   done, and answers `ui.state` with the `busy` it reports (docs/control-protocol.md).
//!
//! There is no Cancel: the engine has no cancellation, and a result thrown away would leave the
//! session holding the program it made (roadmap, "Open").

use crate::Shell;
use crate::Started;
use crate::control::Reply;
use crate::findings::Finding;
use crate::messages::code;
use egui::Ui;
use pathcraft_engine::CommandError;
use serde_json::Value;
use serde_json::json;
use std::sync::mpsc;

/// The commands the shell starts with [`Dispatch::start`](crate::Dispatch::start), and the
/// control channel's `command.run` too: the ones that can take seconds.
pub const LONG: [&str; 3] = ["job.run", "sim.render_png", "sim.stock"];

/// Whether `id` is one of [`LONG`].
pub fn is_long(id: &str) -> bool {
    LONG.contains(&id)
}

/// Commands a chain of [`Next`] runs at most in one go (Calculate runs three per setup at
/// most); beyond it the rest is not run, and the Messages tab says so.
const MAX_STEPS: usize = 1 << 16;

/// The long command under way.
pub(crate) struct Long {
    pub id: String,
    pub params: Value,
    /// What it does, as the strip says it: "Calculating setup top".
    pub doing: String,
    /// When it started, by the UI's clock (s).
    pub since: f64,
    /// What applies its result.
    pub then: Task,
    /// `ui.state`'s `open_job` and `open_job_error` as it started, read only for a shell the
    /// control channel serves: no long command changes the open job, and the job cannot be read
    /// while one runs.
    pub open_job: Option<(Value, Value)>,
}

/// A command a [`Task`] runs, and what applies its result.
pub(crate) struct Run {
    pub id: String,
    pub params: Value,
    pub doing: String,
    pub then: Task,
}

/// What runs after a result was applied.
pub(crate) enum Next {
    Run(Run),
    /// The calculation before an export is done: the export goes on (D61, [`crate::export`]).
    Export(crate::export::Ask),
    Done,
}

/// What applies a long command's result, and what it starts next.
pub(crate) enum Task {
    /// Calculate (`crate::workspace`).
    Calc(Box<crate::workspace::Calculation>),
    /// *Export G-code*: the setup and the sha256 of the files the G-code tab shows.
    Export { setup: String, shown: Vec<String> },
    /// A playback opened; *Locate* then seeks it to its finding.
    Playback { locate: Option<Box<Finding>> },
    /// `command.run` of the control channel: the reply goes back on this channel.
    Reply(mpsc::Sender<Reply>),
}

/// The egui memory key of the running command's reason ([`reason`]).
fn reason_id() -> egui::Id {
    egui::Id::unique("pathcraft_busy_reason")
}

/// Why a widget that runs a command is disabled this frame: the long command under way, as
/// [`Shell::busy_reason`] says it; `None` while none runs. The shell sets it at the start of
/// each frame.
pub fn reason(ctx: &egui::Context) -> Option<String> {
    ctx.data(|d| d.get_temp::<Option<String>>(reason_id()))
        .flatten()
}

/// `text` with its first letter in lower case, for the middle of a sentence.
fn lower_first(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The control channel's reply for a command's result, as `command.run` sends it.
pub(crate) fn reply_of(result: Result<Value, CommandError>) -> Reply {
    result.map_err(|e| {
        serde_json::to_value(&e).unwrap_or_else(|_| crate::control::error(&e.code, e.message))
    })
}

impl Shell {
    /// Whether a long command runs ([`crate::busy`]).
    pub fn busy(&self) -> bool {
        self.long.is_some()
    }

    /// What the long command under way does and its seconds so far: `("Calculating setup
    /// top", 12.4)`; `None` while none runs.
    pub fn busy_doing(&self) -> Option<(&str, f64)> {
        self.long
            .as_ref()
            .map(|l| (l.doing.as_str(), (self.now - l.since).max(0.0)))
    }

    /// The strip's text while a long command runs: "Calculating setup top… 12 s".
    pub fn busy_status(&self) -> Option<String> {
        self.busy_doing()
            .map(|(doing, s)| format!("{doing}… {s:.0} s"))
    }

    /// Why an action that runs a command is disabled while a long command runs: "Calculating
    /// setup top: wait until it is done".
    pub fn busy_reason(&self) -> Option<String> {
        self.busy_doing()
            .map(|(doing, _)| format!("{doing}: wait until it is done"))
    }

    /// `command_running` for command `id` while a long command runs; `None` otherwise.
    pub(crate) fn refusal(&self, id: &str) -> Option<CommandError> {
        let (doing, _) = self.busy_doing()?;
        Some(CommandError::new(
            code::COMMAND_RUNNING,
            format!(
                "{id} did not run: PathCraft is {}; try again when it is done",
                lower_first(doing)
            ),
        ))
    }

    /// Says in the Messages tab that `action` did not run because a long command runs; false
    /// while none runs (the caller goes on).
    pub(crate) fn refused(&mut self, action: &str) -> bool {
        let Some((doing, _)) = self.busy_doing() else {
            return false;
        };
        let text = format!(
            "{action} did not run: PathCraft is {}; try again when it is done",
            lower_first(doing)
        );
        self.msgs.push(
            pathcraft_engine::Severity::Warning,
            code::COMMAND_RUNNING,
            text,
            None,
            None,
        );
        self.repaint = true;
        true
    }

    /// Publishes this frame's [`reason`] for the widgets, and keeps frames coming while a long
    /// command runs, so its time moves on and its result is taken at once.
    pub(crate) fn publish_busy(&self, ctx: &egui::Context) {
        let why = self.busy_reason();
        if why.is_some() {
            ctx.request_repaint();
        }
        ctx.data_mut(|d| d.insert_temp(reason_id(), why));
    }

    /// Draws a region with actions: disabled while a long command runs, its tooltip saying why.
    pub(crate) fn busy_region(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Shell, &mut Ui)) {
        let why = self.busy_reason();
        let r = ui.add_enabled_ui(why.is_none(), |ui| add(self, ui));
        if let Some(why) = why {
            r.response.on_disabled_hover_text(why);
        }
    }

    /// Runs `next` and what follows it, until a command runs on ([`Started::Running`]) or the
    /// chain ends.
    pub(crate) fn drive(&mut self, mut next: Next) {
        for _ in 0..MAX_STEPS {
            match next {
                Next::Done => return,
                Next::Export(ask) => {
                    self.after_recalculate(ask);
                    return;
                }
                Next::Run(run) => {
                    if let Some(e) = self.refusal(&run.id) {
                        // A long command runs already: never wait for it.
                        let result = Err(e);
                        self.record(&run.id, run.params, &result);
                        next = self.resume(run.then, result);
                        continue;
                    }
                    let open_job = self.controlled.then(|| self.read_open_job());
                    match self.dispatch.start(&run.id, run.params.clone()) {
                        Started::Done(result) => {
                            self.record(&run.id, run.params, &result);
                            next = self.resume(run.then, result);
                        }
                        Started::Running => {
                            self.long = Some(Long {
                                id: run.id,
                                params: run.params,
                                doing: run.doing,
                                since: self.now,
                                then: run.then,
                                open_job,
                            });
                            self.repaint = true;
                            return;
                        }
                    }
                }
            }
        }
        self.msgs.push(
            pathcraft_engine::Severity::Error,
            code::COMMAND_RUNNING,
            format!("An action ran {MAX_STEPS} commands in a row; the rest did not run"),
            None,
            None,
        );
    }

    /// Takes the result of the long command under way, once it is in, and applies it as the
    /// synchronous path does; then what follows it starts. Called at the start of every frame
    /// (and by the control channel before it serves requests).
    pub fn poll_long(&mut self) {
        if self.long.is_none() {
            return;
        }
        let Some(result) = self.dispatch.poll() else {
            return;
        };
        let Some(long) = self.long.take() else {
            return;
        };
        self.record(&long.id, long.params, &result);
        self.repaint = true;
        let next = self.resume(long.then, result);
        self.drive(next);
    }

    /// Applies a long command's result; what runs next.
    pub(crate) fn resume(&mut self, then: Task, result: Result<Value, CommandError>) -> Next {
        match then {
            Task::Calc(c) => self.calc_resume(*c, result),
            Task::Export { setup, shown } => {
                self.export_written(&setup, &shown, result);
                Next::Done
            }
            Task::Playback { locate } => {
                self.playback_loaded(result, locate.map(|f| *f));
                Next::Done
            }
            Task::Reply(reply) => {
                // A client that went away no longer needs its answer.
                let _ = reply.send(reply_of(result));
                Next::Done
            }
        }
    }

    /// The open job as `ui.state` reports it: the `job.get` value (or `null` with no job open)
    /// and any other error. The job is read through the shell's `Dispatch` without a log entry,
    /// because reading it changes nothing and is not a user action. While a long command runs,
    /// the job as it started.
    pub(crate) fn read_open_job(&mut self) -> (Value, Value) {
        if let Some(l) = &self.long {
            return l.open_job.clone().unwrap_or_else(|| {
                let e = self.refusal("job.get");
                let e = e.map_or(
                    Value::Null,
                    |e| json!({ "code": e.code, "message": e.message }),
                );
                (Value::Null, e)
            });
        }
        match self.dispatch.invoke("job.get", json!({})) {
            Ok(v) => (v.get("value").cloned().unwrap_or(Value::Null), Value::Null),
            Err(e) if e.code == pathcraft_engine::code::NO_OPEN_JOB => (Value::Null, Value::Null),
            Err(e) => (Value::Null, json!({ "code": e.code, "message": e.message })),
        }
    }

    /// `command.run` of the control channel for a long command: started as the UI starts one,
    /// and answered on `reply` once it is done.
    pub(crate) fn run_for_control(
        &mut self,
        id: String,
        params: Value,
        reply: mpsc::Sender<Reply>,
    ) {
        let doing = format!("Running {id} for the control channel");
        self.drive(Next::Run(Run {
            id,
            params,
            doing,
            then: Task::Reply(reply),
        }));
    }
}
