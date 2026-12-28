//! The engine's own thread (M2e.8): the shell's `Dispatch` with the registry, its session and
//! the panic guard on a worker thread, so a long command (`pathcraft_ui_egui::busy::LONG`) does
//! not hold the window.
//!
//! The thread owns the dispatcher it builds and runs one command at a time from a queue, in the
//! order sent, so the UI's and the control channel's commands keep their order and the session
//! sees exactly the calls the synchronous path makes: the results are the same (architecture
//! §10). [`Worker::invoke`] sends a command and waits for its answer (the shell invokes only
//! while nothing runs); [`Worker::start`] waits at most [`GRACE`] for it, so a quick command is
//! applied in the frame that asked for it, and otherwise leaves it running for
//! [`Worker::poll`]. A dispatcher whose thread has gone answers with an error, never not at all.
//!
//! **Cancel** (M2e.9). Each command [`Worker::start`] leaves running carries a fresh
//! cancellation token ([`Cancel`]); [`Dispatch::cancel`] sets it from the UI thread, and the
//! engine stops at its next checkpoint with `cancelled`, having changed nothing. A cancel after
//! the command finished sets a token nothing reads any more, so it has no effect; the next
//! command gets a token of its own. The oracle checks the same token, so a cancel during the
//! verification stops it too.
//!
//! **Progress** (M2l.3). The same command carries a fresh [`Progress`] the engine reports its
//! stage to; [`Dispatch::progress`] reads it from the UI thread while the command runs.
//!
//! The thread ends when the [`Worker`] is dropped and its command, if any, is done;
//! [`WorkerThread::finish`] joins it then, and gives up waiting for one that still runs (the
//! process ends it: files are written atomically, so nothing is left half-written).

use pathcraft_engine::Cancel;
use pathcraft_engine::CommandError;
use pathcraft_engine::Progress;
use pathcraft_engine::progress::Snapshot;
use pathcraft_ui_egui::Dispatch;
use pathcraft_ui_egui::Started;
use serde_json::Value;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

/// How long [`Worker::start`] waits for a command before the shell shows it as running: below
/// what reads as a delay, so a quick command neither flickers the busy state nor waits a frame.
pub const GRACE: Duration = Duration::from_millis(50);

/// The worker's stack: the engine's recursion was sized on a main thread (8 MiB on Linux and
/// macOS); a spawned thread gets 2 MiB unless asked.
const STACK: usize = 16 << 20;

/// The error code of a command a long command made wait (the shell's `command_running`).
const COMMAND_RUNNING: &str = "command_running";

type Answer = Result<Value, CommandError>;

struct Request {
    id: String,
    params: Value,
    cancel: Cancel,
    progress: Progress,
}

/// What runs commands on the engine's thread: the registry and its session, which take each
/// command's cancellation token and progress report.
pub trait Engine {
    /// Runs command `id`; `cancel` is the token the UI may set while it runs, `progress` where
    /// it reports its stage for the UI to read (M2l.3).
    fn run(&mut self, id: &str, params: Value, cancel: Cancel, progress: Progress) -> Answer;
}

/// The UI's end: a `Dispatch` that hands every command to the engine's thread.
pub struct Worker {
    requests: mpsc::Sender<Request>,
    answers: mpsc::Receiver<Answer>,
    /// The command [`Worker::start`] left running, its cancellation token and its progress.
    running: Option<(String, Cancel, Progress)>,
    /// The command [`Dispatch::start_background`] left running (M2l.11), and its answer once a
    /// later command's wait read it first: the thread answers in the order it was asked.
    background: Option<(String, Option<Answer>)>,
    grace: Duration,
}

/// The engine's thread, to join once the window is gone.
pub struct WorkerThread {
    handle: JoinHandle<()>,
    /// Disconnected when the thread has ended (it holds the sender).
    ended: mpsc::Receiver<()>,
}

/// Starts the engine's thread with the dispatcher `make` builds there (the session's host need
/// not be `Send`); `start` waits `grace` for a command before it is left running.
pub fn spawn<D, F>(make: F, grace: Duration) -> std::io::Result<(Worker, WorkerThread)>
where
    D: Engine + 'static,
    F: FnOnce() -> D + Send + 'static,
{
    let (requests, inbox) = mpsc::channel::<Request>();
    let (outbox, answers) = mpsc::channel::<Answer>();
    let (ended_tx, ended) = mpsc::channel::<()>();
    let handle = std::thread::Builder::new()
        .name("pathcraft-engine".to_owned())
        .stack_size(STACK)
        .spawn(move || {
            let _ended = ended_tx;
            let mut engine = make();
            while let Ok(r) = inbox.recv() {
                let answer = engine.run(&r.id, r.params, r.cancel, r.progress);
                // The UI has gone: nothing waits for the answer.
                if outbox.send(answer).is_err() {
                    break;
                }
            }
        })?;
    Ok((
        Worker {
            requests,
            answers,
            running: None,
            background: None,
            grace,
        },
        WorkerThread { handle, ended },
    ))
}

/// The answer of a thread that has gone.
fn stopped(id: &str) -> CommandError {
    CommandError::new(
        pathcraft_mcp::INTERNAL_PANIC,
        format!(
            "PathCraft's engine thread has stopped, so {id} did not run or its result was lost; \
             nothing was written by it after that. Please report it, and restart PathCraft."
        ),
    )
}

impl Worker {
    /// Reads the background command's answer, which comes before any later command's, and
    /// keeps it for [`Dispatch::poll_background`].
    fn settle_background(&mut self) {
        if let Some((id, answer @ None)) = &mut self.background {
            *answer = Some(self.answers.recv().unwrap_or_else(|_| Err(stopped(id))));
        }
    }

    /// `command_running` for `id` while a started command has not been polled yet.
    fn waits(&self, id: &str) -> Option<CommandError> {
        self.running.as_ref().map(|(r, _, _)| {
            CommandError::new(
                COMMAND_RUNNING,
                format!("{id} did not run: {r} is still running; try again when it is done"),
            )
        })
    }

    fn send(
        &self,
        id: &str,
        params: Value,
        cancel: Cancel,
        progress: Progress,
    ) -> Result<(), CommandError> {
        self.requests
            .send(Request {
                id: id.to_owned(),
                params,
                cancel,
                progress,
            })
            .map_err(|_| stopped(id))
    }
}

impl Dispatch for Worker {
    fn invoke(&mut self, id: &str, params: Value) -> Result<Value, CommandError> {
        if let Some(e) = self.waits(id) {
            return Err(e);
        }
        self.settle_background();
        // The shell waits for it: nothing can cancel it.
        self.send(id, params, Cancel::never(), Progress::none())?;
        self.answers.recv().unwrap_or_else(|_| Err(stopped(id)))
    }

    fn start(&mut self, id: &str, params: Value) -> Started {
        if let Some(e) = self.waits(id) {
            return Started::Done(Err(e));
        }
        self.settle_background();
        let cancel = Cancel::new();
        let progress = Progress::new();
        if let Err(e) = self.send(id, params, cancel.clone(), progress.clone()) {
            return Started::Done(Err(e));
        }
        match self.answers.recv_timeout(self.grace) {
            Ok(answer) => Started::Done(answer),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.running = Some((id.to_owned(), cancel, progress));
                Started::Running
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Started::Done(Err(stopped(id))),
        }
    }

    fn poll(&mut self) -> Option<Result<Value, CommandError>> {
        let id = self.running.as_ref()?.0.clone();
        match self.answers.try_recv() {
            Ok(answer) => {
                self.running = None;
                Some(answer)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                Some(Err(stopped(&id)))
            }
        }
    }

    fn start_background(&mut self, id: &str, params: Value, wait: f64) -> Started {
        if let Some(e) = self.waits(id) {
            return Started::Done(Err(e));
        }
        if let Some((other, _)) = &self.background {
            return Started::Done(Err(CommandError::new(
                COMMAND_RUNNING,
                format!("{id} did not run: {other} is still running; try again when it is done"),
            )));
        }
        // Nobody cancels it: it is one step or a few of playback.
        if let Err(e) = self.send(id, params, Cancel::never(), Progress::none()) {
            return Started::Done(Err(e));
        }
        let wait = Duration::try_from_secs_f64(wait).unwrap_or(Duration::ZERO);
        match self.answers.recv_timeout(wait) {
            Ok(answer) => Started::Done(answer),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.background = Some((id.to_owned(), None));
                Started::Running
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Started::Done(Err(stopped(id))),
        }
    }

    fn poll_background(&mut self, block: bool) -> Option<Result<Value, CommandError>> {
        let (id, kept) = self.background.as_mut()?;
        if let Some(answer) = kept.take() {
            self.background = None;
            return Some(answer);
        }
        let answer = if block {
            self.answers.recv().map_err(|_| stopped(id))
        } else {
            match self.answers.try_recv() {
                Ok(a) => Ok(a),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => Err(stopped(id)),
            }
        };
        self.background = None;
        Some(answer.unwrap_or_else(Err))
    }

    fn can_cancel(&self) -> bool {
        true
    }

    fn cancel(&mut self) -> bool {
        match &self.running {
            Some((_, token, _)) => {
                token.set();
                true
            }
            None => false,
        }
    }

    fn progress(&self) -> Option<Snapshot> {
        self.running.as_ref()?.2.get()
    }
}

impl WorkerThread {
    /// Joins the thread once its [`Worker`] is dropped, waiting at most `wait` for a command
    /// still running; an error says it still ran, or that the thread panicked.
    pub fn finish(self, wait: Duration) -> Result<(), String> {
        match self.ended.recv_timeout(wait) {
            Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
                "a command was still running after {} s; it ends with PathCraft and its result \
                 is not used",
                wait.as_secs_f64()
            )),
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.handle.join().map_err(|payload| {
                    format!(
                        "the engine's thread failed: {}",
                        pathcraft_mcp::crash::sanitize(&pathcraft_mcp::crash::payload_text(
                            payload.as_ref()
                        ))
                    )
                })
            }
        }
    }
}
