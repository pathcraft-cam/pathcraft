//! Autosave and recovery (M2i.10, architecture §9.1 "Files and dialogs").
//!
//! **Autosave.** While the open job has unsaved edits (`job.get`'s `modified`), the shell hands
//! a copy of it, as `job.get` last read it, to the front end's [`AutosaveStore`] once the
//! Preferences' interval (`autosave_minutes`, [`crate::prefs`]) has passed since the first edit
//! not yet written. The store writes it off the UI thread, atomically, into its own folder
//! beside the settings ([`AUTOSAVE_SCHEMA`]), never over the job's file. Nothing is written
//! while the job has no unsaved edits, and the store's file goes as soon as there are none: the
//! job saved, closed or replaced (*Don't save*), its edits undone, autosave turned off, or
//! PathCraft closed ([`Shell::exit`]). A write that fails is a warning, once while the job's
//! edits stay unsaved (again after it was saved or replaced).
//!
//! **Recovery.** A file a PathCraft that did not close left behind (the store hands over only
//! those whose writer is gone, [`AutosaveStore::left`]) is offered on the next start, one at a
//! time, in a modal: the job's name, its file (or none) and when it was written. *Recover*
//! opens it (`job.open` with the job and its file's path: unsaved, *Save* writes its file) and
//! writes it at once as this session's own autosave, then removes the old one; the other files
//! wait for the next start then (a notice says so), so a second recovery never replaces the
//! first's unsaved edits. *Discard* removes it; *Later* keeps it for the next start. What the
//! store could not do while it looked for the files (a lock, the folder) is a start-up notice. Files named on the command line wait until
//! the offers are answered. A file that is too large, not JSON, not an autosave or holds a job
//! the engine does not open is a start-up notice and is set aside under another name, never
//! deleted unread and never offered again.

use crate::Shell;
use crate::icons::Icon;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The schema id of an autosave file (`{"schema", "written_unix", "path", "job"}`: the seconds
/// since 1970 (UTC) it was written at, the job's file or `null`, and the job as `job.get`
/// returns it).
pub const AUTOSAVE_SCHEMA: &str = "pathcraft.autosave/1";

/// The largest autosave file read or written; a larger one is set aside. The job inside it is
/// opened by `job.open`, whose job format takes at most 16 MiB of job text
/// (`pathcraft_job`'s `MAX_FILE_BYTES`); the rest is room for the path and the other keys.
pub const MAX_AUTOSAVE_BYTES: usize = (16 << 20) + (8 << 10);

/// The longest path of a job file kept from an autosave file, in bytes.
const MAX_PATH_BYTES: usize = 4096;

/// The recovery prompt's buttons.
pub const RECOVER: &str = "Recover";
pub const DISCARD: &str = "Discard";
pub const LATER: &str = "Later";

/// The open job as the shell hands it to the store.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The job, as `job.get` last returned it (unsaved edits included).
    pub job: Value,
    /// The job's file, if it has one.
    pub path: Option<String>,
}

impl Snapshot {
    /// The file's bytes, written at `written_unix` (seconds since 1970, UTC).
    pub fn to_bytes(&self, written_unix: u64) -> Result<Vec<u8>, String> {
        let v = json!({
            "schema": AUTOSAVE_SCHEMA,
            "written_unix": written_unix,
            "path": self.path,
            "job": self.job,
        });
        serde_json::to_vec(&v).map_err(|e| format!("the job cannot be written as JSON: {e}"))
    }
}

/// A file another PathCraft left behind, as the store found it at start.
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    /// The store's name for it (what [`AutosaveStore::discard`] and
    /// [`AutosaveStore::set_aside`] take).
    pub id: String,
    /// Its bytes (at most [`MAX_AUTOSAVE_BYTES`] and one), or why they cannot be read.
    pub bytes: Result<Vec<u8>, String>,
}

/// An autosave file that can be recovered.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: String,
    pub job: Value,
    pub path: Option<String>,
    pub written_unix: u64,
}

impl Found {
    /// The job's name, or what stands for it.
    pub fn name(&self) -> String {
        self.job["meta"]["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| "A job without a name".to_owned())
    }
}

/// Reads an autosave file: what can be recovered, or why it cannot.
pub fn parse(id: &str, bytes: &[u8]) -> Result<Found, String> {
    if bytes.len() > MAX_AUTOSAVE_BYTES {
        return Err(format!("it is larger than {MAX_AUTOSAVE_BYTES} bytes"));
    }
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("it is not valid JSON ({e})"))?;
    if v["schema"] != AUTOSAVE_SCHEMA {
        return Err(format!("it is not a {AUTOSAVE_SCHEMA} file"));
    }
    let written_unix = v["written_unix"]
        .as_u64()
        .ok_or("its `written_unix` is not a whole number of seconds")?;
    let path = match &v["path"] {
        Value::Null => None,
        Value::String(p)
            if !p.is_empty() && p.len() <= MAX_PATH_BYTES && !p.chars().any(char::is_control) =>
        {
            Some(p.clone())
        }
        _ => return Err("its `path` is neither null nor a file path".to_owned()),
    };
    let job = v.get("job").cloned().unwrap_or(Value::Null);
    if !job.is_object() {
        return Err("it holds no job".to_owned());
    }
    Ok(Found {
        id: id.to_owned(),
        job,
        path,
        written_unix,
    })
}

/// Where the front end keeps the autosave files. Every call returns at once: the writes and
/// removals run in order, off the UI thread, and report failures through
/// [`AutosaveStore::failures`].
pub trait AutosaveStore {
    /// The files PathCraft sessions that are gone left behind (read once, at start).
    fn left(&mut self) -> Vec<Left>;
    /// Writes `snapshot` as this session's file, over its last one.
    fn write(&mut self, snapshot: Snapshot);
    /// Removes this session's file, if there is one.
    fn remove(&mut self);
    /// Removes a file [`AutosaveStore::left`] handed over.
    fn discard(&mut self, id: &str);
    /// Keeps a file [`AutosaveStore::left`] handed over under another name, which it returns,
    /// so it is never offered again.
    fn set_aside(&mut self, id: &str) -> String;
    /// What failed since the last call.
    fn failures(&mut self) -> Vec<String>;
    /// The time now in seconds since 1970 (UTC), if the clock can tell.
    fn now_unix(&self) -> Option<u64>;
}

/// The shell's autosave state.
#[derive(Default)]
pub(crate) struct Autosave {
    pub store: Option<Box<dyn AutosaveStore>>,
    /// The files to offer after the one shown.
    pub queue: Vec<Found>,
    /// The file the recovery prompt shows.
    pub offer: Option<Found>,
    /// This session's file was written and not removed since.
    pub written: bool,
    /// The job changed since it was last written.
    pub changed: bool,
    /// When (the UI's clock) the first change not yet written was seen.
    pub since: Option<f64>,
    /// A failure was reported while the job's edits stay unsaved.
    pub failed: bool,
}

impl std::fmt::Debug for Autosave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Autosave")
            .field("store", &self.store.is_some())
            .field("queue", &self.queue.len())
            .field("offer", &self.offer.as_ref().map(|o| &o.id))
            .field("written", &self.written)
            .field("changed", &self.changed)
            .field("since", &self.since)
            .finish()
    }
}

/// `unix` seconds as a UTC date and time, `2026-12-14 10:05 UTC`.
pub fn utc_text(unix: u64) -> String {
    let days = unix / 86_400;
    let secs = unix % 86_400;
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        secs / 3600,
        secs % 3600 / 60
    )
}

/// The date of `days` since 1970-01-01. Source: H. Hinnant, "chrono-Compatible Low-Level Date
/// Algorithms" (2013), `civil_from_days`, for days on or after the epoch.
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days.saturating_add(719_468);
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

/// How long before `now` `then` was, in words (`12 minutes ago`); nothing when the clock
/// cannot say or `then` is ahead of it.
pub fn ago_text(then: u64, now: Option<u64>) -> Option<String> {
    let secs = now?.checked_sub(then)?;
    let (n, unit) = match secs {
        0..60 => return Some("less than a minute ago".to_owned()),
        60..3600 => (secs / 60, "minute"),
        3600..86_400 => (secs / 3600, "hour"),
        _ => (secs / 86_400, "day"),
    };
    let s = if n == 1 { "" } else { "s" };
    Some(format!("{n} {unit}{s} ago"))
}

impl Shell {
    /// The front end's autosave store (M2i.10): the files left by a PathCraft that did not
    /// close are offered on the first frame, and the open job with unsaved edits is written to
    /// it at the Preferences' interval.
    pub fn with_autosave(mut self, store: Box<dyn AutosaveStore>) -> Self {
        self.autosave.store = Some(store);
        self
    }

    /// The autosave file the recovery prompt offers, while it is open.
    pub fn recovery_offer(&self) -> Option<&Found> {
        self.autosave.offer.as_ref()
    }

    /// PathCraft closes cleanly: this session's autosave file goes (the job's edits were
    /// saved, or *Don't save* dropped them).
    pub fn exit(&mut self) {
        if let Some(s) = self.autosave.store.as_mut()
            && self.autosave.written
        {
            s.remove();
            self.autosave.written = false;
        }
    }

    /// Reads the files left behind (first frame): each one that is not one to recover is a
    /// start-up notice and is set aside; the others are offered, oldest first.
    pub(crate) fn load_autosave(&mut self) {
        let Some(s) = self.autosave.store.as_mut() else {
            return;
        };
        let mut notices = Vec::new();
        let mut found = Vec::new();
        for left in s.left() {
            let read = left
                .bytes
                .map_err(|e| format!("it cannot be read ({e})"))
                .and_then(|b| parse(&left.id, &b));
            match read {
                Ok(f) => found.push(f),
                Err(why) => {
                    let kept = s.set_aside(&left.id);
                    notices.push(format!(
                        "an autosave file ({}) cannot be recovered: {why}; it is kept as {kept}",
                        left.id
                    ));
                }
            }
        }
        notices.extend(
            s.failures()
                .into_iter()
                .map(|e| format!("the autosave folder: {e}")),
        );
        for n in notices {
            self.notice(n);
        }
        found.sort_by_key(|f| f.written_unix);
        let mut found = found.into_iter();
        self.autosave.offer = found.next();
        self.autosave.queue = found.rev().collect();
    }

    /// Notes that the job changed (after every `job.get`): it is written once the interval
    /// has passed.
    pub(crate) fn autosave_changed(&mut self) {
        self.autosave.changed = true;
        if self.autosave.since.is_none() {
            self.autosave.since = Some(self.now);
        }
    }

    /// Writes the job when it is due, removes the file when nothing is unsaved, and says what
    /// failed (every frame).
    pub(crate) fn autosave_frame(&mut self, ctx: &egui::Context) {
        let minutes = self.prefs().autosave_minutes;
        let now = self.now;
        let Some(store) = self.autosave.store.as_mut() else {
            return;
        };
        let failures = store.failures();
        let unsaved = self.ws.job.as_ref().filter(|j| j.modified);
        match unsaved {
            Some(j) if minutes > 0 => {
                if self.autosave.changed {
                    let since = *self.autosave.since.get_or_insert(now);
                    let due = since + f64::from(minutes) * 60.0;
                    if now >= due {
                        store.write(Snapshot {
                            job: j.job.clone(),
                            path: j.path.clone(),
                        });
                        self.autosave.written = true;
                        self.autosave.changed = false;
                        self.autosave.since = None;
                    } else if let Ok(left) = std::time::Duration::try_from_secs_f64(due - now) {
                        ctx.request_repaint_after(left);
                    }
                }
            }
            _ => {
                self.autosave.changed = false;
                self.autosave.since = None;
                self.autosave.failed = false;
                if self.autosave.written {
                    store.remove();
                    self.autosave.written = false;
                }
            }
        }
        if failures.is_empty() {
            return;
        }
        if !self.autosave.failed {
            self.autosave.failed = true;
            self.msgs.push(
                Severity::Warning,
                code::AUTOSAVE_FAILED,
                format!(
                    "the job cannot be autosaved: {}; save it to keep its edits",
                    failures.join("; ")
                ),
                None,
                None,
            );
        }
    }

    /// The recovery prompt, while a file is offered: modal, over the whole window.
    pub(crate) fn recovery_ui(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.autosave.offer.clone() else {
            return;
        };
        let now = self.autosave.store.as_ref().and_then(|s| s.now_unix());
        let busy = self.busy_reason();
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("recovery_prompt"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                theme::heading(ui, "Recover unsaved work?");
                ui.add_space(theme::space::S);
                ui.label(
                    "PathCraft did not close the last time, and a job with unsaved edits was \
                     written aside:",
                );
                ui.add_space(theme::space::S);
                ui.label(egui::RichText::new(offer.name()).strong());
                ui.add(
                    egui::Label::new(match &offer.path {
                        Some(p) => format!("File: {p}"),
                        None => "Not saved to a file yet".to_owned(),
                    })
                    .wrap(),
                );
                let when = utc_text(offer.written_unix);
                ui.label(match ago_text(offer.written_unix, now) {
                    Some(ago) => format!("Written {when} ({ago})"),
                    None => format!("Written {when}"),
                });
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    let r = ui
                        .add_enabled(
                            busy.is_none(),
                            ActionButton::new(RECOVER).icon(Icon::Open).primary(),
                        )
                        .on_hover_text(
                            "Opens the job with its unsaved edits (job.open); Save writes its \
                             file",
                        );
                    let r = match &busy {
                        Some(why) => r.on_disabled_hover_text(why.as_str()),
                        None => r,
                    };
                    if r.clicked() {
                        answer = Some(RECOVER);
                    }
                    if ui
                        .add(ActionButton::new(DISCARD).icon(Icon::Remove))
                        .on_hover_text("Deletes the autosave file; its edits are lost")
                        .clicked()
                    {
                        answer = Some(DISCARD);
                    }
                    if theme::button(ui, LATER)
                        .on_hover_text("Keeps the autosave file; PathCraft offers it next time")
                        .clicked()
                    {
                        answer = Some(LATER);
                    }
                });
            });
        let Some(answer) = answer else {
            return;
        };
        self.repaint = true;
        self.autosave.offer = self.autosave.queue.pop();
        match answer {
            RECOVER => {
                if self.recover(offer) {
                    // The others wait for the next start: recovering one more would replace
                    // this job's unsaved edits and its file here.
                    let waiting = self.autosave.queue.len()
                        + usize::from(self.autosave.offer.take().is_some());
                    self.autosave.queue.clear();
                    if waiting > 0 {
                        self.notice(format!(
                            "{waiting} more autosave file(s) wait: PathCraft offers them at its \
                             next start, once this job is saved or closed"
                        ));
                    }
                }
            }
            DISCARD => {
                if let Some(s) = self.autosave.store.as_mut() {
                    s.discard(&offer.id);
                }
            }
            _ => {}
        }
    }

    /// *Recover*: the job opens with its file's path and its edits unsaved, and is written at
    /// once as this session's file before the old one goes. A job the engine does not open is
    /// set aside, with why.
    fn recover(&mut self, offer: Found) -> bool {
        let mut params = json!({ "job": offer.job, "discard": true });
        if let Some(p) = &offer.path {
            params["path"] = json!(p);
        }
        self.begin(crate::messages::Scope::Job);
        if self.open_job_in("job.open", params) {
            // Written now, not after the interval: the old file goes right after it.
            if let Some(j) = self.ws.job.as_ref().filter(|j| j.modified)
                && let Some(s) = self.autosave.store.as_mut()
            {
                s.write(Snapshot {
                    job: j.job.clone(),
                    path: j.path.clone(),
                });
                self.autosave.written = true;
                self.autosave.changed = false;
                self.autosave.since = None;
            }
            if let Some(s) = self.autosave.store.as_mut() {
                s.discard(&offer.id);
            }
            return true;
        }
        // The engine's error is in the Messages tab; the file is kept aside.
        let kept = self
            .autosave
            .store
            .as_mut()
            .map(|s| s.set_aside(&offer.id))
            .unwrap_or_default();
        self.msgs.push(
            Severity::Error,
            code::RECOVERY_FAILED,
            format!(
                "the autosave file ({}) cannot be recovered: the job does not open; it is kept \
                 as {kept}",
                offer.id
            ),
            None,
            None,
        );
        false
    }
}

#[cfg(test)]
mod tests;
