//! Long commands off the UI thread (M2e.8, the owner's request of 2026-11-11).
//!
//! `job.run` (Calculate, Export), the `sim.render_png` and `sim.stock` Calculate runs after a
//! verification failure, the `sim.stock` that opens a playback, and the imports below
//! ([`LONG`]) take from a few milliseconds to tens of seconds (`job.run` on
//! `17-hemisphere-r25`: about 20 s in a release build). The shell starts them with
//! [`Dispatch::start`](crate::Dispatch::start): the desktop app's worker thread runs them while
//! frames keep drawing, and the shell takes the result with
//! [`Dispatch::poll`](crate::Dispatch::poll) at the start of a frame. A dispatcher without a
//! worker (the tests, the trait's defaults) runs them at once, and the result is applied within
//! the same call. Either way one function applies it ([`Shell::resume`]), so the program, the
//! report, the messages and the Commands tab are the same.
//!
//! An action that runs commands one after another is a [`Task`], and each result says what
//! runs next ([`Next`]): Calculate runs `job.run` for each setup and, after
//! `verification_failed`, `sim.render_png` and `sim.stock`; *Recalculate* the calculation, then
//! the export; *Locate* opens the playback, then seeks to the finding.
//!
//! **While one runs** ([`Shell::busy`]) no other command runs, since the dispatcher would make
//! the window wait for the long one:
//! - the regions with actions are disabled, with the running command as the reason in their
//!   tooltips ([`Shell::busy_region`], [`reason`]): the ribbon's groups, the program bar's
//!   buttons, the job tree, the inspector, the Verify and Messages tabs and the canvas's
//!   buttons. The status bar and the program bar show what runs and for how long
//!   ([`Shell::busy_status`]).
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
//! **Progress** (M2l.3). A `job.run` reports its stage to the dispatcher
//! ([`Dispatch::progress`](crate::Dispatch::progress)): the overlay names it under the time
//! (planning operation k of n by name, linking it, writing the G-code, verifying it) with a
//! progress bar over the operations, the post and the verification, and names the operations
//! whose plans came from the session's plan cache ([`Shell::busy_stage`]); the program bar and
//! the status bar name the stage too.
//!
//! **Nesting** (M5.20): `job.nest` packs copies of the parts off the UI thread too, with
//! *Cancel* (`crate::nest`); a cancelled nest stores nothing.
//!
//! **Replace file…** (M2n.3): `part.replace` reads a part's new file off the UI thread too, with
//! *Cancel* (`crate::replace_file`); a cancelled one changes nothing.
//!
//! **Import** (M2e.9): `part.import` reads a part off the UI thread too, from every place the
//! UI imports (the ribbon, the 3D view's empty state, the start screen, the recent files,
//! dropped files); the `job.new` and `job.edit` that follow it are quick and run when it is
//! done, and the 3D view's `view.scene`, which imports every part the engine does not keep
//! already (`pathcraft_engine::parts_cache`: a new file, or a part placed anew), is a long
//! command of its own ([`Task::Scene`]). Several dropped parts are one [`Task::Import`], one part
//! after another.
//!
//! **Cancel** (M2e.9, the owner's request of 2026-11-11). While a long command runs, the job
//! tree is greyed under an overlay that says what runs, for how long, and has *Cancel*
//! ([`Shell::busy_overlay`], [`CANCEL`]; the status bar says the same, [`Shell::busy_lines`]).
//! *Cancel* asks the dispatcher ([`Dispatch::cancel`](crate::Dispatch::cancel)) to stop the
//! command, and the overlay says it is stopping ([`STOPPING`]): the engine stops at its next
//! checkpoint, in the generators and in the oracle's verification, stock snapshots and playback
//! alike. The command then ends with `cancelled`, having changed nothing, and the shell applies
//! that as a cancellation ([`Shell::cancelled`]): nothing of the task is applied, nothing that
//! would follow it runs, and the Messages tab says what stayed as it was. A cancel that comes
//! after the command was done changes nothing of its result, which applies as usual; only what
//! would follow it does not start. Of a calculation of several setups, those calculated before
//! stay calculated. A dispatcher that cannot cancel (the defaults) shows *Cancel* disabled.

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
pub const LONG: [&str; 7] = [
    "job.run",
    "job.nest",
    "sim.render_png",
    "sim.stock",
    "part.import",
    "part.replace",
    "view.scene",
];

/// The accessibility name of the overlay's *Cancel* (its text: "Cancel").
pub const CANCEL: &str = "Cancel the running command";

/// The overlay's *Cancel* hint once a cancel was asked (it is disabled then).
pub const STOPPING: &str =
    "Stopping: the command ends at its next checkpoint, during the verification too";

/// The start of the overlay's line that names the operations whose plans came from the cache.
pub const FROM_CACHE: &str = "Plans from the cache: ";

/// The stage a long command reported (M2l.3), as the overlay and the program bar show it.
#[derive(Debug, Clone, PartialEq)]
pub struct BusyStage {
    /// "Planning operation 2 of 5: rough", "Verifying the G-code".
    pub words: String,
    /// The share done, 0 to 1: the progress bar's.
    pub fraction: f32,
    /// "Plans from the cache: face, holes" when the cache held any so far.
    pub cached: Option<String>,
}

/// The width of the overlay over the job tree at most (points); it never depends on its text,
/// so the text does not move while its seconds count (M2e.4's rule for the playback bar).
const OVERLAY_WIDTH: f32 = 260.0;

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
    /// What it does, as the status bar says it: "Calculating setup top".
    pub doing: String,
    /// When it started, by the UI's clock (s).
    pub since: f64,
    /// What applies its result.
    pub then: Task,
    /// `ui.state`'s `open_job` and `open_job_error` as it started, read only for a shell the
    /// control channel serves: no long command changes the open job, and the job cannot be read
    /// while one runs.
    pub open_job: Option<(Value, Value)>,
    /// A cancel was asked ([`Shell::cancel_long`]).
    pub cancel: bool,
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
    /// *Send to machine* (M2k.1): the file to write and the sender to start with it.
    Send(Box<crate::send::Sending>),
    /// A playback opened; *Locate* then seeks it to its finding.
    Playback { locate: Option<Box<Finding>> },
    /// `command.run` of the control channel: the reply goes back on this channel.
    Reply(mpsc::Sender<Reply>),
    /// Parts imported one after another (`crate::files`).
    Import(Box<crate::files::Import>),
    /// The 3D view's scene, for the setup selected when it started.
    /// The 3D view of `setup`, in the frame of operation `op` (a rotary setup's, M6.16).
    Scene {
        setup: Option<String>,
        op: Option<String>,
    },
    /// `job.nest` for a setup (M5.20, `crate::nest`).
    Nest { setup: String },
    /// `part.replace` of a part with the file at `path` (M2n.3, `crate::replace_file`).
    Replace { part: String, path: String },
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

    /// "Stopping…" while a cancel is asked: the command stops at its next checkpoint, whatever
    /// stage it is in.
    pub fn busy_stopping(&self) -> Option<String> {
        self.long.as_ref()?.cancel.then(|| "Stopping…".to_owned())
    }

    /// The overlay's two lines while a long command runs, the one source of the busy wording:
    /// what runs ("Calculating toolpaths…") and its time ("12 s"; once a cancel is asked,
    /// "Stopping… 12 s").
    pub fn busy_lines(&self) -> Option<(String, String)> {
        let (doing, s) = self.busy_doing()?;
        let time = format!("{s:.0} s");
        let detail = match self.busy_stopping() {
            Some(stopping) => format!("{stopping} {time}"),
            None => time,
        };
        Some((format!("{doing}…"), detail))
    }

    /// The status bar's job status while a long command runs: the overlay's lines on one,
    /// "Calculating toolpaths… 12 s", and the stage once the command reports one
    /// ("Calculating toolpaths… 12 s · Planning operation 2 of 5: rough").
    pub fn busy_status(&self) -> Option<String> {
        let (doing, time) = self.busy_lines()?;
        Some(match self.busy_stage() {
            Some(stage) => format!("{doing} {time} · {}", stage.words),
            None => format!("{doing} {time}"),
        })
    }

    /// The stage the long command under way reported last (M2l.3,
    /// [`Dispatch::progress`](crate::Dispatch::progress)); `None` while none runs or it
    /// reported none.
    pub fn busy_stage(&self) -> Option<BusyStage> {
        self.long.as_ref()?;
        let p = self.dispatch.progress()?;
        let cached = match p.cached.as_slice() {
            [] => None,
            names => Some(format!("{FROM_CACHE}{}", names.join(", "))),
        };
        Some(BusyStage {
            words: p.stage.words(),
            fraction: p.fraction(),
            cached,
        })
    }

    /// Whether the overlay's *Cancel* can stop the long command under way: one runs, no cancel
    /// was asked yet, and the dispatcher can cancel.
    pub fn can_cancel_long(&self) -> bool {
        self.long.as_ref().is_some_and(|l| !l.cancel) && self.dispatch.can_cancel()
    }

    /// *Cancel* (the overlay's, or the control channel's `ui.cancel`): asks the dispatcher to
    /// stop the long command under way. False when none runs, a cancel was asked already, or
    /// the dispatcher cannot cancel.
    pub fn cancel_long(&mut self) -> bool {
        if !self.can_cancel_long() || !self.dispatch.cancel() {
            return false;
        }
        if let Some(l) = &mut self.long {
            l.cancel = true;
        }
        self.repaint = true;
        true
    }

    /// Says in the Messages tab what a cancellation left as it was (an info).
    pub(crate) fn cancel_note(&mut self, text: String) {
        self.msgs.push(
            pathcraft_engine::Severity::Info,
            pathcraft_engine::code::CANCELLED,
            text,
            None,
            None,
        );
        self.repaint = true;
    }

    /// Applies a cancellation: the command `id` of `then` ended with `cancelled` (`error`), or
    /// was not started because an earlier one was cancelled. Nothing of the task applies.
    pub(crate) fn cancelled(&mut self, then: Task, error: CommandError) {
        match then {
            Task::Calc(c) => self.calc_cancelled(*c),
            Task::Export { setup, .. } => {
                let words = self.setup_words(&setup);
                self.cancel_note(format!("Export of {words} cancelled; nothing was written"));
            }
            Task::Send(s) => {
                let words = self.setup_words(&s.setup);
                self.cancel_note(format!(
                    "Send to machine of {words} cancelled; nothing was started"
                ));
            }
            Task::Playback { .. } => {
                self.cancel_note("Opening the playback cancelled".to_owned());
            }
            Task::Reply(reply) => {
                // A client that went away no longer needs its answer.
                let _ = reply.send(reply_of(Err(error)));
            }
            Task::Import(im) => self.import_cancelled(*im),
            Task::Scene { setup, op } => self.scene_cancelled(setup, op, error),
            Task::Nest { setup } => self.nest_cancelled(&setup),
            Task::Replace { part, .. } => self.replace_cancelled(&part),
        }
    }

    /// What follows a command whose cancel came after it was done: it does not start.
    fn stop(&mut self, next: Next) {
        match next {
            Next::Done => {}
            Next::Export(_) => {
                self.cancel_note("Export cancelled: it did not start".to_owned());
            }
            Next::Run(run) => {
                let e = CommandError::new(
                    pathcraft_engine::code::CANCELLED,
                    format!("{} did not start: cancelled", run.id),
                );
                self.cancelled(run.then, e);
            }
        }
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
                                cancel: false,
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
        match result {
            Err(e) if e.code == pathcraft_engine::code::CANCELLED => self.cancelled(long.then, e),
            result => {
                let next = self.resume(long.then, result);
                if long.cancel {
                    // The cancel came after the command was done: its result stands, and
                    // nothing after it starts.
                    if !matches!(next, Next::Done) {
                        self.stop(next);
                    } else {
                        self.cancel_note(format!(
                            "{} was done before it could stop; its result stands",
                            long.doing
                        ));
                    }
                } else {
                    self.drive(next);
                }
            }
        }
    }

    /// Applies a long command's result; what runs next.
    pub(crate) fn resume(&mut self, then: Task, result: Result<Value, CommandError>) -> Next {
        match then {
            Task::Calc(c) => self.calc_resume(*c, result),
            Task::Export { setup, shown } => {
                self.export_written(&setup, &shown, result);
                Next::Done
            }
            Task::Send(s) => {
                self.send_written(*s, result);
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
            Task::Import(im) => self.import_resume(*im, result),
            Task::Scene { setup, op } => {
                self.scene_loaded(setup, op, result);
                Next::Done
            }
            Task::Nest { setup } => {
                self.nest_resume(&setup, result);
                Next::Done
            }
            Task::Replace { part, path } => {
                self.replace_resume(&part, &path, result);
                Next::Done
            }
        }
    }

    /// The overlay over the job tree while a long command runs (`area`, the tree's room): the
    /// tree drawn under it is greyed, and the overlay says what runs, for how long, and has
    /// *Cancel*. Its box has a fixed width and its text starts at its left edge, so nothing
    /// moves while the seconds count.
    pub(crate) fn busy_overlay(&mut self, ui: &mut Ui, area: egui::Rect) {
        use crate::theme;
        let Some((doing, detail)) = self.busy_lines() else {
            return;
        };
        ui.painter()
            .rect_filled(area, 0.0, theme::color::PANEL.gamma_multiply(0.75));
        let margin = theme::space::M;
        let width = (area.width() - 2.0 * margin).clamp(80.0, OVERLAY_WIDTH);
        let top = area.top() + (area.height() / 3.0).min(160.0);
        let rect = egui::Rect::from_min_size(
            egui::pos2(area.center().x - width / 2.0, top),
            egui::vec2(width, area.bottom() - top),
        );
        let stage = self.busy_stage();
        let can = self.can_cancel_long();
        let asked = self.long.as_ref().is_some_and(|l| l.cancel);
        let mut clicked = false;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        egui::Frame::new()
            .fill(theme::color::RIBBON)
            .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
            .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
            .inner_margin(egui::Margin::same(margin as i8))
            .show(&mut child, |ui| {
                let inner = width - 2.0 * margin;
                ui.set_width(inner);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(theme::size::ICON));
                    ui.add(egui::Label::new(doing.as_str()).truncate())
                        .on_hover_text(doing.as_str());
                });
                ui.add(egui::Label::new(detail.as_str()).truncate());
                if let Some(stage) = &stage {
                    ui.add(egui::Label::new(stage.words.as_str()).truncate())
                        .on_hover_text(stage.words.as_str());
                    ui.add(
                        egui::ProgressBar::new(stage.fraction)
                            .desired_width(inner)
                            .desired_height(theme::space::S),
                    );
                    if let Some(cached) = &stage.cached {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(cached.as_str()).color(theme::color::LABEL),
                            )
                            .truncate(),
                        )
                        .on_hover_text(cached.as_str());
                    }
                }
                ui.add_space(theme::space::S);
                let why = if asked {
                    STOPPING
                } else {
                    "This front end cannot cancel a command"
                };
                let r = ui
                    .add_enabled(can, theme::ActionButton::new("Cancel").named(CANCEL))
                    .on_hover_text(
                        "Stops it: nothing it would change is changed, nothing is written",
                    )
                    .on_disabled_hover_text(why);
                clicked = r.clicked();
            });
        if clicked {
            self.cancel_long();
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
