//! The UI side of the desktop app's control channel (`docs/control-protocol.md`).
//!
//! The front end's transport (the app's local socket) turns each request line into a
//! [`UiRequest`] and hands it to the UI thread through an [`Outbox`]; the shell's frame takes it
//! from the [`Inbox`] and answers on the request's own reply channel. Requests run on the UI
//! thread at the start of a frame, before the frame's widgets, in the order they arrived, so a
//! command an agent sends runs between UI actions, never during one. `command.run` goes through
//! [`Shell::call`], the same guarded `Dispatch` every UI action uses, and is logged in the
//! Commands tab like one.
//!
//! While a long command runs (M2e.8, [`crate::busy`]), `command.run` and every request after it
//! wait in order until it is done; `ui.state` and `ui.screenshot` before them are answered at
//! once, `ui.state` with its `busy`, and `ui.cancel` asks the long command to stop as the
//! overlay's *Cancel* does (M2e.9). A `command.run` of a long command ([`crate::busy::LONG`])
//! starts as the UI's do and is answered once it is done, so the window stays live.
//!
//! Waking the UI: [`Outbox::submit`] queues the request and calls `request_repaint` on the egui
//! context, which the inbox records on its first frame; requests sent before that frame wait in
//! the queue for it.

use crate::Shell;
use egui::ColorImage;
use egui::Context;
use egui::ScreenshotCallback;
use egui::ViewportCommand;
use pathcraft_engine::commands::render::Image;
use pathcraft_engine::commands::render::encode_png;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc;

/// Requests waiting for the UI thread at most; a request beyond it is answered `busy`.
pub const MAX_QUEUED: usize = 64;
/// Requests the UI thread takes per frame at most; the rest wait for the next frame, which is
/// requested at once, so a burst cannot stall a frame for long.
pub const MAX_PER_FRAME: usize = 16;
/// Screenshots waiting for their frame at most.
pub const MAX_SCREENSHOTS: usize = 8;
/// Frames a screenshot may wait for its capture; after that it fails (a renderer that does not
/// capture, such as the headless harness, would otherwise hold its slot for ever).
pub const SCREENSHOT_FRAMES: u64 = 30;

/// The commands that replace the open job: after one that succeeds, the window shows the new
/// job (or the start screen) as after the UI's own action.
pub const REPLACES_JOB: [&str; 3] = ["job.open", "job.new", "job.close"];

/// Error codes of the control channel (the command's own codes pass through `command.run`).
pub mod code {
    /// The request line is not JSON.
    pub const PARSE_ERROR: &str = "parse_error";
    /// The request is JSON but not a request object.
    pub const INVALID_REQUEST: &str = "invalid_request";
    /// No such method.
    pub const UNKNOWN_METHOD: &str = "unknown_method";
    /// The method's params are wrong.
    pub const INVALID_PARAMS: &str = "invalid_params";
    /// The line is longer than the limit; it was discarded.
    pub const LINE_TOO_LONG: &str = "line_too_long";
    /// No `hello` with the right token yet; the connection is closed.
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// Too many requests or connections at once; try again.
    pub const BUSY: &str = "busy";
    /// The UI did not answer in time (a minimized window may not draw frames).
    pub const TIMEOUT: &str = "timeout";
    /// The window has closed.
    pub const UI_CLOSED: &str = "ui_closed";
    /// The frame could not be captured or encoded.
    pub const SCREENSHOT_FAILED: &str = "screenshot_failed";
}

/// An error object as the protocol sends it: `{ "code", "message" }`.
pub fn error(code: &str, message: impl Into<String>) -> Value {
    json!({ "code": code, "message": message.into() })
}

/// What the UI thread answers: the result, or an error object (`{ "code", "message", … }`; a
/// command's error is its whole `CommandError`).
pub type Reply = Result<Value, Value>;

/// A request the UI thread runs.
#[derive(Debug, Clone, PartialEq)]
pub enum UiRequest {
    /// `command.run`: registry command `id` with `params`, through the shell's `Dispatch`.
    CommandRun { id: String, params: Value },
    /// `ui.state`: what the shell shows.
    State,
    /// `ui.screenshot`: a PNG of the next frame.
    Screenshot,
    /// `ui.cancel`: the overlay's *Cancel* on the long command under way (M2e.9). Answered at
    /// once, ahead of the requests that wait for that command.
    Cancel,
}

/// A request with the channel its answer goes back on.
pub struct Pending {
    pub request: UiRequest,
    pub reply: mpsc::Sender<Reply>,
}

type Waker = Arc<Mutex<Option<Context>>>;

/// The transport's end: queues requests for the UI thread. Cheap to clone, one per connection.
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::SyncSender<Pending>,
    waker: Waker,
}

impl Outbox {
    /// Queues `request` and wakes the UI. The answer arrives on the returned receiver; a
    /// full queue is `busy`, a closed window `ui_closed`.
    pub fn submit(&self, request: UiRequest) -> Result<mpsc::Receiver<Reply>, Value> {
        let (reply, answer) = mpsc::channel();
        match self.tx.try_send(Pending { request, reply }) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => {
                return Err(error(
                    code::BUSY,
                    format!("{MAX_QUEUED} requests are already waiting for the UI; try again"),
                ));
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                return Err(error(code::UI_CLOSED, "the PathCraft window has closed"));
            }
        }
        let ctx = self
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
        Ok(answer)
    }
}

/// The UI thread's end: runs queued requests at the start of each frame.
pub struct Inbox {
    rx: mpsc::Receiver<Pending>,
    /// Requests taken while a long command ran that wait for it, in arrival order (at most
    /// [`MAX_QUEUED`]).
    held: std::collections::VecDeque<Pending>,
    waker: Waker,
    /// Ticket, the frame it was requested in, the reply.
    screenshots: Vec<(u64, u64, mpsc::Sender<Reply>)>,
    /// Captured frames by ticket: each screenshot's callback sends its image here when the
    /// renderer has read it back; the next frame answers it on the UI thread.
    captured_tx: mpsc::Sender<(u64, Arc<ColorImage>)>,
    captured_rx: mpsc::Receiver<(u64, Arc<ColorImage>)>,
    next_ticket: u64,
    frame: u64,
}

/// A connected [`Outbox`] and [`Inbox`].
pub fn channel() -> (Outbox, Inbox) {
    let (tx, rx) = mpsc::sync_channel(MAX_QUEUED);
    let waker: Waker = Arc::new(Mutex::new(None));
    let (captured_tx, captured_rx) = mpsc::channel();
    (
        Outbox {
            tx,
            waker: Arc::clone(&waker),
        },
        Inbox {
            rx,
            held: std::collections::VecDeque::new(),
            waker,
            screenshots: Vec::new(),
            captured_tx,
            captured_rx,
            next_ticket: 0,
            frame: 0,
        },
    )
}

impl Inbox {
    /// Call at the start of every frame, before the shell draws: answers screenshots the
    /// last frame captured, then runs up to [`MAX_PER_FRAME`] queued requests in order.
    pub fn serve(&mut self, shell: &mut Shell, ctx: &Context) {
        {
            let mut waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
            if waker.is_none() {
                *waker = Some(ctx.clone());
            }
        }
        self.frame = self.frame.wrapping_add(1);
        // The shell's own first-frame command goes first, as without a control channel; then a
        // long command's result, if it is in.
        shell.controlled = true;
        shell.start();
        shell.poll_long();
        self.deliver_screenshots(ctx);
        self.expire_screenshots(ctx);
        for _ in 0..MAX_PER_FRAME {
            let held = if shell.busy() {
                None
            } else {
                self.held.pop_front()
            };
            let p = match held {
                Some(p) => p,
                None if shell.busy() && self.held.len() >= MAX_QUEUED => return,
                None => match self.rx.try_recv() {
                    Ok(p) => p,
                    Err(_) => return,
                },
            };
            // While a long command runs, a command waits, and so does everything after it.
            let waits = matches!(p.request, UiRequest::CommandRun { .. })
                || (!self.held.is_empty() && p.request != UiRequest::Cancel);
            if shell.busy() && waits {
                self.held.push_back(p);
                continue;
            }
            match p.request {
                UiRequest::CommandRun { id, params } if crate::busy::is_long(&id) => {
                    shell.run_for_control(id, params, p.reply);
                }
                UiRequest::CommandRun { id, params } => {
                    let result = shell.call(&id, params);
                    // A job opened, started or closed replaces the window's workspace, as the
                    // UI's own Open, New job and Close job do (M2l.24).
                    if result.is_ok() && REPLACES_JOB.contains(&id.as_str()) {
                        shell.job_replaced(id != "job.close");
                    }
                    let reply = crate::busy::reply_of(result);
                    // A client that went away no longer needs its answer.
                    let _ = p.reply.send(reply);
                }
                UiRequest::State => {
                    let _ = p.reply.send(Ok(ui_state(shell)));
                }
                UiRequest::Screenshot => self.request_screenshot(ctx, p.reply),
                UiRequest::Cancel => {
                    let command = shell.long.as_ref().map(|l| l.id.clone());
                    let cancelling = shell.cancel_long();
                    let _ = p.reply.send(Ok(json!({
                        "command": command,
                        "cancelling": cancelling,
                    })));
                }
            }
        }
        // More may be waiting: take them next frame.
        ctx.request_repaint();
    }

    fn request_screenshot(&mut self, ctx: &Context, reply: mpsc::Sender<Reply>) {
        if self.screenshots.len() >= MAX_SCREENSHOTS {
            let _ = reply.send(Err(error(
                code::BUSY,
                format!("{MAX_SCREENSHOTS} screenshots are already waiting for a frame"),
            )));
            return;
        }
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.screenshots.push((ticket, self.frame, reply));
        // The renderer calls this once it has read the frame back (eframe: after the frame that
        // took it); the image waits in the channel for the next frame, which it asks for.
        let captured = self.captured_tx.clone();
        let waker = ctx.clone();
        let callback = ScreenshotCallback::new(move |image| {
            // An inbox that is gone no longer needs the image.
            let _ = captured.send((ticket, image));
            waker.request_repaint();
        });
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(callback));
        ctx.request_repaint();
    }

    fn deliver_screenshots(&mut self, ctx: &Context) {
        let ppp = ctx.pixels_per_point();
        // A callback runs once, so the channel holds at most one image per ticket; an image
        // whose screenshot has expired is dropped here.
        for _ in 0..MAX_SCREENSHOTS {
            let Ok((ticket, image)) = self.captured_rx.try_recv() else {
                break;
            };
            let Some(at) = self.screenshots.iter().position(|(t, _, _)| *t == ticket) else {
                continue;
            };
            let (_, _, reply) = self.screenshots.remove(at);
            let _ = reply.send(screenshot_result(&image, ppp));
        }
    }

    fn expire_screenshots(&mut self, ctx: &Context) {
        let frame = self.frame;
        self.screenshots.retain(|(_, asked, reply)| {
            let waiting = frame.saturating_sub(*asked) <= SCREENSHOT_FRAMES;
            if !waiting {
                let _ = reply.send(Err(error(
                    code::SCREENSHOT_FAILED,
                    format!(
                        "no frame was captured within {SCREENSHOT_FRAMES} frames; the renderer \
                         may not support screenshots"
                    ),
                )));
            }
            waiting
        });
        if !self.screenshots.is_empty() {
            // Keep frames coming until every capture has arrived or expired (eframe delivers a
            // capture in the frame after the one that took it).
            ctx.request_repaint();
        }
    }

    /// Requests waiting for a long command to finish.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Screenshots requested and not yet captured.
    pub fn screenshots_waiting(&self) -> usize {
        self.screenshots.len()
    }
}

/// The `ui.screenshot` result for a captured frame: `{ width, height, pixels_per_point,
/// png_base64 }`, the PNG RGB 8-bit (the window is opaque, so alpha is dropped).
pub fn screenshot_result(image: &ColorImage, pixels_per_point: f32) -> Reply {
    let [w, h] = image.size;
    let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(error(code::SCREENSHOT_FAILED, "the frame is too large"));
    };
    if w == 0 || h == 0 || image.pixels.len() != w.saturating_mul(h) {
        return Err(error(
            code::SCREENSHOT_FAILED,
            format!("the captured frame is empty or malformed ({w} × {h})"),
        ));
    }
    let mut rgb = Vec::with_capacity(image.pixels.len().saturating_mul(3));
    for p in &image.pixels {
        rgb.extend_from_slice(&[p.r(), p.g(), p.b()]);
    }
    let png = encode_png(&Image { width, height, rgb })
        .map_err(|e| error(code::SCREENSHOT_FAILED, format!("PNG encoding failed: {e}")))?;
    Ok(json!({
        "width": width,
        "height": height,
        "pixels_per_point": pixels_per_point,
        "png_base64": pathcraft_engine::base64::encode(&png),
    }))
}

/// The `ui.state` result: what the shell shows (tabs, setups, notices, the Messages tab, the
/// Commands log, the long command under way) and the open job. The job is read with `job.get`
/// through the shell's `Dispatch` without a log entry, because reading it changes nothing and is
/// not a user action; while a long command runs, as it was when that started
/// ([`Shell::read_open_job`]).
pub fn ui_state(shell: &mut Shell) -> Value {
    let log: Vec<Value> = shell
        .log
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "params": r.params,
                "error": r.error.as_ref().map(|(c, m)| json!({ "code": c, "message": m })),
                "cli": r.cli_line(),
                "count": r.count,
            })
        })
        .collect();
    let (open_job, open_job_error) = shell.read_open_job();
    let busy = shell.long.as_ref().map_or(Value::Null, |l| {
        json!({
            "command": l.id,
            "doing": l.doing,
            "seconds": (shell.now - l.since).max(0.0),
            "stopping": shell.busy_stopping(),
        })
    });
    json!({
        "ribbon_tab": shell.ribbon.label(),
        // The left panel is the job tree (M2b.17): one view, and the node selected in it.
        "left_tab": "Job tree",
        "selected_node": shell.selected_node(),
        "bottom_tab": shell.bottom.label(),
        // The panels' collapsed states and the sizes the user gave them (M2b.9).
        "panels": shell.panel_layout().panels_value(),
        "setups": shell.setups,
        "selected_setup": shell.setup,
        "notices": shell.notices,
        "status_bar": shell.status_items(),
        "messages": shell.messages_state(),
        "command_count": shell.command_count,
        "log": log,
        "open_job": open_job,
        "open_job_error": open_job_error,
        "busy": busy,
    })
}

/// A shell with an optional control inbox: what the app hands each frame.
pub struct Controlled {
    pub shell: Shell,
    pub inbox: Option<Inbox>,
}

impl Controlled {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(inbox) = &mut self.inbox {
            inbox.serve(&mut self.shell, ui.ctx());
        }
        self.shell.ui(ui);
    }
}

#[cfg(test)]
mod tests;
