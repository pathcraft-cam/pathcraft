//! The Messages tab (architecture §9.1, M2b.3): the errors, warnings and notes of the actions,
//! each with its severity, a plain-language explanation of its code (the engine's table,
//! [`pathcraft_engine::explain`], and the shell's own codes in [`UI_EXPLANATIONS`]), where it
//! points (click to locate: an editor field, a part, an operation, a G-code line, a point in
//! the 3D view, the Verify tab) and what to do; a count badge on the tab and a short toast for
//! a new error.
//!
//! **When a message goes** (golden rule 2: nothing is dropped silently). Each action that runs
//! commands starts with [`Messages::begin`] and its [`Scope`]: what it works on (the job file,
//! an editor, a setup's calculation, …). Then:
//!
//! * the notes (`info`) of earlier actions move to *Earlier*: they say what an action did, and
//!   the next action is another;
//! * the errors and warnings of an earlier action of the same scope move to *Earlier*: the new
//!   run reports again what still applies (a calculation of setup `top` replaces the messages of
//!   the last calculation of `top`, an apply of an editor those of its last apply);
//! * a job opened or created ([`Messages::new_job`]) moves every message of earlier actions to
//!   *Earlier*, except the start-up problems: they were about the job that was closed;
//! * *Clear messages* moves every current message to *Earlier*.
//!
//! Errors and warnings of other scopes stay. *Earlier* keeps the last [`MAX_EARLIER`]
//! messages, and the tab says how many older ones it no longer holds; one action adds at most
//! [`MAX_PER_ACTION`] messages, and one more says how many it had beyond them.

use crate::BottomTab;
use crate::Selection;
use crate::Shell;
use crate::icons::Icon;
use crate::theme;
use crate::theme::ActionButton;
use crate::workspace::location_text;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::Diagnostic;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use pathcraft_engine::explain::Explanation;
use pathcraft_engine::explain::explain_at;
use serde_json::Value;
use serde_json::json;

/// Earlier messages kept at most; older ones are counted, not kept.
pub const MAX_EARLIER: usize = 500;
/// Messages one action adds at most; one more says how many it had beyond them.
pub const MAX_PER_ACTION: usize = 200;
/// How long a toast stays, in seconds of the UI's clock.
pub const TOAST_SECONDS: f64 = 6.0;

/// Codes of the messages the shell raises itself (the engine's codes are in
/// [`pathcraft_engine::explain`]).
pub mod code {
    /// Something loaded at start (machine library, fonts, renderer, command list) did not load.
    pub const START_UP: &str = "start_up";
    /// An editor field does not read as its type; nothing was sent.
    pub const INVALID_FIELD: &str = "invalid_field";
    /// An editor's values equal the job's; nothing was sent.
    pub const NOTHING_CHANGED: &str = "nothing_changed";
    /// Export is locked (not calculated, out of date, failed).
    pub const EXPORT_LOCKED: &str = "export_locked";
    /// Export without an output path.
    pub const NO_OUTPUT_PATH: &str = "no_output_path";
    /// The exported files differ from the program the G-code tab shows.
    pub const EXPORT_MISMATCH: &str = "export_mismatch";
    /// A diagnostic the shell could not decode, kept with its raw text.
    pub const UNREADABLE_DIAGNOSTIC: &str = "unreadable_diagnostic";
    /// One action reported more messages than the tab lists for it.
    pub const MORE_MESSAGES: &str = "more_messages";
    /// The 3D view of a job without a setup (shown in the view).
    pub const NO_SETUP: &str = "no_setup";
    /// A file dialog was asked for where there is none (M2b.5).
    pub const NO_FILE_DIALOG: &str = "no_file_dialog";
    /// The file dialog failed, or answered with a path that cannot be used.
    pub const FILE_DIALOG_FAILED: &str = "file_dialog_failed";
    /// A file whose extension names no format PathCraft reads.
    pub const UNKNOWN_FILE_TYPE: &str = "unknown_file_type";
    /// A part where a job file was asked for, or a job file where a part was.
    pub const WRONG_FILE_TYPE: &str = "wrong_file_type";
    /// Save as… to a name that does not end in `.json`.
    pub const JOB_FILE_EXTENSION: &str = "job_file_extension";
    /// A part without a job, and no machine to start a job for it.
    pub const NO_MACHINE: &str = "no_machine";
    /// The recent files list could not be stored.
    pub const RECENT_NOT_SAVED: &str = "recent_not_saved";
    /// A dropped file was not used (too many, a second job, parts whose job did not open).
    pub const DROP_LEFT_OUT: &str = "drop_left_out";
    /// A dropped file came without a usable path.
    pub const DROPPED_PATH_UNUSABLE: &str = "dropped_path_unusable";
    /// The tool library could not be stored (M2b.25).
    pub const LIBRARY_NOT_SAVED: &str = "library_not_saved";
    /// A tool or preset was saved to the tool library, or removed from it (M2b.25).
    pub const LIBRARY_SAVED: &str = "library_saved";

    pub const ALL: [&str; 20] = [
        START_UP,
        INVALID_FIELD,
        NOTHING_CHANGED,
        EXPORT_LOCKED,
        NO_OUTPUT_PATH,
        EXPORT_MISMATCH,
        UNREADABLE_DIAGNOSTIC,
        MORE_MESSAGES,
        NO_SETUP,
        NO_FILE_DIALOG,
        FILE_DIALOG_FAILED,
        UNKNOWN_FILE_TYPE,
        WRONG_FILE_TYPE,
        JOB_FILE_EXTENSION,
        NO_MACHINE,
        RECENT_NOT_SAVED,
        DROP_LEFT_OUT,
        DROPPED_PATH_UNUSABLE,
        LIBRARY_NOT_SAVED,
        LIBRARY_SAVED,
    ];
}

const fn ui(
    code: &'static str,
    title: &'static str,
    meaning: &'static str,
    action: &'static str,
) -> Explanation {
    Explanation {
        code,
        title,
        meaning,
        action,
    }
}

/// The explanations of the shell's own codes.
pub const UI_EXPLANATIONS: &[Explanation] = &[
    ui(
        code::START_UP,
        "Problem at start",
        "Something PathCraft loads when it starts (the machine library, a font, the 3D \
         renderer, the list of commands) did not load; the message names it. The rest of the \
         app works without it.",
        "Fix the file or setting the message names and start PathCraft again.",
    ),
    ui(
        code::INVALID_FIELD,
        "Field not readable",
        "The field's text does not read as what the field holds (a number, a whole number, a \
         choice), so nothing was sent.",
        "Correct the marked field and apply again.",
    ),
    ui(
        code::NOTHING_CHANGED,
        "Nothing to apply",
        "The editor's values are the job's values, so no command was sent.",
        "Change a value first.",
    ),
    ui(
        code::EXPORT_LOCKED,
        "Export locked",
        "Only a program the oracle verified for the job as it is now can be exported: the \
         setup is not calculated, has an operation out of date, or its verification failed.",
        "Calculate the setup and fix its blocking findings (Verify tab).",
    ),
    ui(
        code::NO_OUTPUT_PATH,
        "No output file",
        "Export needs the path of the file to write.",
        "Type the output file's path in the Export tab.",
    ),
    ui(
        code::EXPORT_MISMATCH,
        "Written file differs from the program shown",
        "The files written differ from the program the G-code tab shows, which should never \
         happen because the calculation is deterministic.",
        "Calculate and export again, compare the files, and report it if it happens again.",
    ),
    ui(
        code::UNREADABLE_DIAGNOSTIC,
        "Message not readable",
        "The engine returned a message the app could not decode; it is shown with its raw \
         text.",
        "Report it with the command from the Commands tab.",
    ),
    ui(
        code::MORE_MESSAGES,
        "More messages than listed",
        "The action reported more messages than the tab lists for one action.",
        "Fix the problems listed and run the action again; the command in the Commands tab, \
         run with pathcraft-cli, prints them all.",
    ),
    ui(
        code::NO_SETUP,
        "No setup yet",
        "The 3D view shows one setup's part and stock, and the job has no setup.",
        "Add a setup in the Job tab.",
    ),
    ui(
        code::NO_FILE_DIALOG,
        "No file dialog",
        "This front end has no native file dialog, so a file cannot be picked from one.",
        "Type the file's absolute path beside the button instead.",
    ),
    ui(
        code::FILE_DIALOG_FAILED,
        "File dialog failed",
        "The system's file dialog could not be shown, or it answered with a path that cannot \
         be used (not absolute); nothing was opened or saved.",
        "Type the file's absolute path instead; on Linux, check that a desktop portal is \
         running.",
    ),
    ui(
        code::UNKNOWN_FILE_TYPE,
        "File type not read",
        "The file's extension names no format PathCraft reads: it opens job files (.json) and \
         imports STL, 3MF, STEP (.step, .stp), DXF and SVG parts.",
        "Export the file in one of these formats, or give it its right extension.",
    ),
    ui(
        code::WRONG_FILE_TYPE,
        "Wrong kind of file",
        "A part was picked where a job file was asked for, or a job file where a part was; \
         nothing was run.",
        "Open job files with Open…, import parts with Import part…, or drop either on the \
         window.",
    ),
    ui(
        code::JOB_FILE_EXTENSION,
        "Job file name",
        "A job file ends in .json; a name with another extension was given, so nothing was \
         saved.",
        "Save again with a name ending in .json, or without an extension (.pcjob.json is \
         added).",
    ),
    ui(
        code::NO_MACHINE,
        "No machine for a new job",
        "A part without an open job starts a new job, which needs a machine, and the machine \
         library is empty.",
        "Fix the machine library (see the start-up messages), or open a job first.",
    ),
    ui(
        code::RECENT_NOT_SAVED,
        "Recent files not saved",
        "The action is done, but the list of recent files could not be written to the \
         settings; it is kept until PathCraft closes.",
        "Check that PathCraft's settings directory (in the user's configuration directory) can be written.",
    ),
    ui(
        code::DROP_LEFT_OUT,
        "Dropped file not used",
        "One drop opens at most one job and a limited number of files, and parts dropped \
         with a job that did not open are not imported into another; this file was left out.",
        "Drop it again on its own, or open it with Open… or Import part….",
    ),
    ui(
        code::DROPPED_PATH_UNUSABLE,
        "Dropped file without a path",
        "The dropped file came without an absolute path PathCraft can use (it is relative, \
         or not valid text).",
        "Open it with Open… or Import part…, or rename the file or its directory.",
    ),
    ui(
        code::LIBRARY_NOT_SAVED,
        "Tool library not saved",
        "The tool library could not be written to PathCraft's settings (no configuration \
         directory, or the file cannot be written), so it stays as it was. The job is not \
         affected.",
        "Check that the configuration directory (PATHCRAFT_CONFIG_DIR, else the platform's) \
         exists and can be written, then save again.",
    ),
    ui(
        code::LIBRARY_SAVED,
        "Tool library saved",
        "The tool library in PathCraft's settings was changed as the message says; jobs keep \
         their own copies of their tools.",
        "Nothing to do.",
    ),
];

/// The explanation of an engine code or of one of the shell's own.
pub fn explanation(code: &str) -> Option<&'static Explanation> {
    explanation_at(code, None)
}

/// [`explanation`] of a code reported at `location`, which can change it
/// ([`pathcraft_engine::explain::explain_at`]: `parse` in a command's params).
pub fn explanation_at(code: &str, location: Option<&Location>) -> Option<&'static Explanation> {
    explain_at(code, location).or_else(|| UI_EXPLANATIONS.iter().find(|x| x.code == code))
}

/// What an action works on; a new run of the same scope replaces its errors and warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Starting the app (the machine library, fonts, the command list).
    Start,
    /// New job, Open, Save and Save as.
    Job,
    /// Undo and Redo.
    History,
    /// An editor's apply or a remove, by the editor's key: `op:<id>`, `setup:<id>`,
    /// `part:<id>`, `tool:<id>`, `new-op`, `new-setup`, `new-tool`, `machine`.
    Edit(String),
    /// Import part (a new job for the part included).
    Import,
    /// Files dropped onto the window: one drop, whatever it opens and imports.
    Drop,
    /// The calculation of a setup.
    Calc(String),
    /// The export of a setup.
    Export(String),
}

impl Scope {
    /// What the tab says a message came from.
    pub fn label(&self) -> String {
        match self {
            Scope::Start => "start-up".to_owned(),
            Scope::Job => "job file".to_owned(),
            Scope::History => "undo and redo".to_owned(),
            Scope::Import => "import".to_owned(),
            Scope::Drop => "dropped files".to_owned(),
            Scope::Calc(s) => format!("calculation of setup {s}"),
            Scope::Export(s) => format!("export of setup {s}"),
            Scope::Edit(key) => match key.split_once(':') {
                Some(("op", id)) => format!("operation {id}"),
                Some(("setup", id)) => format!("setup {id}"),
                Some(("part", id)) => format!("part {id}"),
                Some(("tool", id)) => format!("tool {id}"),
                _ => key.replace('-', " "),
            },
        }
    }
}

/// One message.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Unique and increasing: the order the messages came in.
    pub seq: u64,
    pub severity: Severity,
    pub code: String,
    pub text: String,
    /// Where the engine says it points.
    pub location: Option<Location>,
    /// An editor field the shell's own message is about: the editor's key (as in [`Scope`])
    /// and the field's pointer.
    pub field: Option<(String, String)>,
    pub scope: Scope,
    /// The command that reported it; `None` for the shell's own messages.
    pub command: Option<String>,
    /// A problem listed with an error (each problem of `invalid_job`): that error's `seq`.
    pub part_of: Option<u64>,
}

impl Message {
    /// The code and the message, with where it points: `invalid_job: … (at job /setups/0)`.
    pub fn line(&self) -> String {
        match &self.location {
            Some(l) => format!("{}: {} (at {})", self.code, self.text, location_text(l)),
            None => format!("{}: {}", self.code, self.text),
        }
    }

    pub fn explanation(&self) -> Option<&'static Explanation> {
        explanation_at(&self.code, self.location.as_ref())
    }
}

/// Current messages by severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub info: usize,
}

/// The short note for a new error.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub seq: u64,
    pub title: String,
    pub text: String,
    /// When it was first shown (the UI's clock); `None` until then.
    pub since: Option<f64>,
}

/// Where a message points, for click-to-locate.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// An editor (its key, as in [`Scope::Edit`]) and a field in it (a pointer into the value
    /// it edits; empty for the editor itself).
    Field { editor: String, pointer: String },
    /// The machine choice in the Setup tab.
    Machine,
    /// A line (1-based) of a file (an index into the selected setup's files) in the G-code tab.
    Gcode { file: usize, line: usize },
    /// A point in the setup's workpiece frame, in the 3D view.
    Point([f64; 3]),
    /// The findings of a setup's calculation in the Verify tab.
    Verify(String),
}

/// Every message of the session: the current ones and the earlier ones.
#[derive(Debug, Default)]
pub struct Messages {
    current: Vec<Message>,
    earlier: Vec<Message>,
    /// Earlier messages no longer kept ([`MAX_EARLIER`]).
    trimmed: usize,
    next: u64,
    scope: Option<Scope>,
    /// The first `seq` of the action under way.
    action_start: u64,
    /// Messages the action under way added, and the message counting those beyond
    /// [`MAX_PER_ACTION`] (its `seq` and the count).
    added: usize,
    over: Option<(u64, u64)>,
    toast: Option<Toast>,
}

impl Messages {
    /// Starts an action of `scope`: earlier notes, and the errors and warnings of the last
    /// action of the same scope, move to *Earlier* (the module's rule).
    pub fn begin(&mut self, scope: Scope) {
        let (keep, go): (Vec<Message>, Vec<Message>) = std::mem::take(&mut self.current)
            .into_iter()
            .partition(|m| m.severity != Severity::Info && m.scope != scope);
        self.current = keep;
        self.retire(go);
        self.scope = Some(scope);
        self.action_start = self.next;
        self.added = 0;
        self.over = None;
    }

    /// A job was opened or created: the messages of earlier actions, except the start-up
    /// problems, move to *Earlier*.
    pub fn new_job(&mut self) {
        let start = self.action_start;
        let (keep, go): (Vec<Message>, Vec<Message>) = std::mem::take(&mut self.current)
            .into_iter()
            .partition(|m| m.seq >= start || m.scope == Scope::Start);
        self.current = keep;
        self.retire(go);
    }

    /// Every current message moves to *Earlier* (the user's *Clear messages*).
    pub fn clear(&mut self) {
        let go = std::mem::take(&mut self.current);
        self.retire(go);
        self.toast = None;
    }

    fn retire(&mut self, go: Vec<Message>) {
        self.earlier.extend(go);
        self.earlier.sort_by_key(|m| m.seq);
        let excess = self.earlier.len().saturating_sub(MAX_EARLIER);
        if excess > 0 {
            self.earlier.drain(..excess);
            self.trimmed = self.trimmed.saturating_add(excess);
        }
    }

    /// Adds a message to the action under way; returns its `seq`, or `None` when the action
    /// has reached [`MAX_PER_ACTION`] (the count of the rest is then one message of its own).
    pub fn push(
        &mut self,
        severity: Severity,
        code: &str,
        text: impl Into<String>,
        location: Option<Location>,
        command: Option<&str>,
    ) -> Option<u64> {
        self.push_in(severity, code, text.into(), location, command, None)
    }

    /// [`Messages::push`], listed under error `part_of`.
    fn push_in(
        &mut self,
        severity: Severity,
        code: &str,
        text: String,
        location: Option<Location>,
        command: Option<&str>,
        part_of: Option<u64>,
    ) -> Option<u64> {
        let scope = self.scope.clone().unwrap_or(Scope::Start);
        if self.added >= MAX_PER_ACTION {
            let text = |n: u64| format!("{n} more messages of this action are not listed");
            match &mut self.over {
                Some((seq, n)) => {
                    *n = n.saturating_add(1);
                    let (seq, n) = (*seq, *n);
                    if let Some(m) = self.current.iter_mut().find(|m| m.seq == seq) {
                        m.text = text(n);
                    }
                }
                None => {
                    let seq = self.add(Message {
                        seq: 0,
                        severity: Severity::Warning,
                        code: code::MORE_MESSAGES.to_owned(),
                        text: text(1),
                        location: None,
                        field: None,
                        scope,
                        command: command.map(str::to_owned),
                        part_of: None,
                    });
                    self.over = Some((seq, 1));
                }
            }
            return None;
        }
        self.added += 1;
        Some(self.add(Message {
            seq: 0,
            severity,
            code: code.to_owned(),
            text,
            location,
            field: None,
            scope,
            command: command.map(str::to_owned),
            part_of,
        }))
    }

    fn add(&mut self, mut m: Message) -> u64 {
        m.seq = self.next;
        self.next = self.next.saturating_add(1);
        if m.severity == Severity::Error && m.part_of.is_none() {
            let title = m
                .explanation()
                .map_or_else(|| m.code.clone(), |x| x.title.to_owned());
            self.toast = Some(Toast {
                seq: m.seq,
                title,
                text: m.text.clone(),
                since: None,
            });
        }
        let seq = m.seq;
        self.current.push(m);
        seq
    }

    /// A field problem of an editor (the shell's own).
    pub fn field(&mut self, editor: &str, pointer: &str, text: impl Into<String>) {
        if let Some(seq) = self.push(Severity::Error, code::INVALID_FIELD, text, None, None)
            && let Some(m) = self.current.iter_mut().find(|m| m.seq == seq)
        {
            m.field = Some((editor.to_owned(), pointer.to_owned()));
        }
    }

    /// A problem an editor found in its edit before sending it (the job's validator, M2b.4),
    /// listed under error `part_of` when given; `field` is the editor's key and the pointer of
    /// the field that shows it (empty for the editor itself) when the editor has one. Returns
    /// its `seq`, as [`Messages::push`].
    pub fn edit_problem(
        &mut self,
        d: &Diagnostic,
        command: &str,
        part_of: Option<u64>,
        field: Option<(&str, &str)>,
    ) -> Option<u64> {
        let seq = self.push_in(
            d.severity,
            &d.code,
            d.message.clone(),
            d.location.clone(),
            Some(command),
            part_of,
        )?;
        if let Some((editor, pointer)) = field
            && let Some(m) = self.current.iter_mut().find(|m| m.seq == seq)
        {
            m.field = Some((editor.to_owned(), pointer.to_owned()));
        }
        Some(seq)
    }

    /// A command's error, with every problem it carries listed under it.
    pub fn error(&mut self, e: &CommandError, command: &str) {
        let parent = self.push(
            Severity::Error,
            &e.code,
            e.message.clone(),
            e.location.clone(),
            Some(command),
        );
        for d in &e.diagnostics {
            self.diagnostic(d, command, parent);
        }
    }

    fn diagnostic(&mut self, d: &Diagnostic, command: &str, parent: Option<u64>) {
        self.push_in(
            d.severity,
            &d.code,
            d.message.clone(),
            d.location.clone(),
            Some(command),
            parent,
        );
    }

    /// The `diagnostics` of a command's result; one that does not decode is kept with its raw
    /// text.
    pub fn diagnostics(&mut self, result: &Value, command: &str) {
        let Some(list) = result["diagnostics"].as_array() else {
            return;
        };
        for d in list {
            match serde_json::from_value::<Diagnostic>(d.clone()) {
                Ok(d) => self.diagnostic(&d, command, None),
                Err(_) => {
                    self.push(
                        Severity::Warning,
                        code::UNREADABLE_DIAGNOSTIC,
                        d.to_string(),
                        None,
                        Some(command),
                    );
                }
            }
        }
    }

    pub fn current(&self) -> &[Message] {
        &self.current
    }

    pub fn earlier(&self) -> &[Message] {
        &self.earlier
    }

    /// Earlier messages no longer kept.
    pub fn trimmed(&self) -> usize {
        self.trimmed
    }

    /// The current errors and warnings (what the badge counts).
    pub fn problems(&self) -> impl Iterator<Item = &Message> {
        self.current.iter().filter(|m| m.severity != Severity::Info)
    }

    pub fn find(&self, seq: u64) -> Option<&Message> {
        self.current
            .iter()
            .chain(&self.earlier)
            .find(|m| m.seq == seq)
    }

    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for m in &self.current {
            match m.severity {
                Severity::Error => c.errors += 1,
                Severity::Warning => c.warnings += 1,
                Severity::Info => c.info += 1,
            }
        }
        c
    }

    pub fn toast(&self) -> Option<&Toast> {
        self.toast.as_ref()
    }

    pub fn dismiss_toast(&mut self) {
        self.toast = None;
    }

    /// Starts the toast's clock at `now` and ends it after [`TOAST_SECONDS`]; returns the
    /// seconds it has left.
    pub fn tick_toast(&mut self, now: f64) -> Option<f64> {
        let t = self.toast.as_mut()?;
        let since = *t.since.get_or_insert(now);
        let left = TOAST_SECONDS - (now - since);
        if left <= 0.0 || !left.is_finite() {
            self.toast = None;
            return None;
        }
        Some(left)
    }
}

/// The target of a JSON pointer into the job: the editor of the setup, operation, part or
/// tool it names, and the rest of the pointer as the field. A pointer of a rejected edit
/// points into the job as the edit would have left it; an item the current job lacks is the
/// new one of the editor the message came from (`new-op`, `new-setup`, `new-tool`).
pub fn job_target(job: &Value, pointer: &str, scope: &Scope) -> Option<Target> {
    let tokens: Vec<&str> = pointer.strip_prefix('/')?.split('/').collect();
    let id = |v: Option<&Value>| v.and_then(|x| x["id"].as_str()).map(str::to_owned);
    let rest = |n: usize| -> String {
        tokens
            .get(n..)
            .filter(|r| !r.is_empty())
            .map(|r| format!("/{}", r.join("/")))
            .unwrap_or_default()
    };
    let index = |t: Option<&&str>| t.and_then(|t| t.parse::<usize>().ok());
    let new = |editor: &str| (*scope == Scope::Edit(editor.to_owned())).then(|| editor.to_owned());
    let field = |editor: String, pointer: String| Some(Target::Field { editor, pointer });
    match tokens.first().copied() {
        Some("machine") => Some(Target::Machine),
        Some("setups") => {
            let i = index(tokens.get(1))?;
            let setup = job["setups"].get(i);
            if tokens.get(2) == Some(&"operations") {
                let j = index(tokens.get(3))?;
                let op = setup.and_then(|s| s["operations"].get(j));
                return match id(op) {
                    Some(op) => field(format!("op:{op}"), rest(4)),
                    None => field(new("new-op")?, rest(4)),
                };
            }
            match id(setup) {
                Some(s) => field(format!("setup:{s}"), rest(2)),
                None => field(new("new-setup")?, rest(2)),
            }
        }
        Some(list @ ("parts" | "tools")) => {
            let i = index(tokens.get(1))?;
            let kind = if list == "parts" { "part" } else { "tool" };
            match id(job[list].get(i)) {
                Some(x) => field(format!("{kind}:{x}"), rest(2)),
                None if kind == "tool" => field(new("new-tool")?, rest(2)),
                None => None,
            }
        }
        _ => None,
    }
}

/// The part whose file is `path`.
fn part_with_path(job: &Value, path: &str) -> Option<String> {
    job["parts"]
        .as_array()?
        .iter()
        .find(|p| p["source"]["path"] == path)
        .and_then(|p| p["id"].as_str())
        .map(str::to_owned)
}

impl Shell {
    /// Starts an action (the module's rule for what it clears).
    pub(crate) fn begin(&mut self, scope: Scope) {
        self.msgs.begin(scope);
    }

    /// A problem found while starting: kept in `notices` (`ui.state`) and shown in the
    /// Messages tab.
    pub(crate) fn notice(&mut self, text: String) {
        let scope = self.msgs.scope.replace(Scope::Start);
        self.msgs
            .push(Severity::Warning, code::START_UP, text.clone(), None, None);
        self.msgs.scope = scope;
        self.notices.push(text);
    }

    /// The Messages tab's messages.
    pub fn messages(&self) -> &Messages {
        &self.msgs
    }

    /// The current errors and warnings as [`Message::line`]s, oldest first.
    pub fn problem_lines(&self) -> Vec<String> {
        self.msgs.problems().map(Message::line).collect()
    }

    /// *Clear messages*: every current message moves to *Earlier*.
    pub fn clear_messages(&mut self) {
        self.msgs.clear();
    }

    /// Where message `seq` points, if anywhere the shell can show.
    pub fn message_target(&self, seq: u64) -> Option<Target> {
        let m = self.msgs.find(seq)?;
        if let Some((editor, pointer)) = &m.field {
            return Some(Target::Field {
                editor: editor.clone(),
                pointer: pointer.clone(),
            });
        }
        if m.code == pathcraft_engine::commands::run::VERIFICATION_FAILED
            && let Scope::Calc(s) | Scope::Export(s) = &m.scope
        {
            return Some(Target::Verify(s.clone()));
        }
        let job = self.ws.job.as_ref();
        match m.location.as_ref()? {
            Location::Job { pointer } => job_target(&job?.job, pointer, &m.scope),
            Location::File {
                path, pointer: p, ..
            } => {
                let j = job?;
                if let Some(p) = p
                    && j.path.as_deref() == Some(path.as_str())
                {
                    return job_target(&j.job, p, &m.scope);
                }
                part_with_path(&j.job, path).map(|id| Target::Field {
                    editor: format!("part:{id}"),
                    pointer: String::new(),
                })
            }
            Location::Op { op_id } => job?.find_op(op_id).map(|_| Target::Field {
                editor: format!("op:{op_id}"),
                pointer: String::new(),
            }),
            Location::Point { at } if at.iter().all(|c| c.is_finite()) => Some(Target::Point(*at)),
            Location::GcodeLine { line } => Some(Target::Gcode {
                file: 0,
                line: usize::try_from(*line).ok()?,
            }),
            Location::Param { .. } | Location::Point { .. } => None,
        }
    }

    /// Click-to-locate: shows what message `seq` points at (selects and opens its editor and
    /// focuses the field, shows its G-code line, centres the 3D view on its point, or opens
    /// the Verify tab). Returns whether anything was shown.
    pub fn locate_message(&mut self, seq: u64) -> bool {
        let Some(target) = self.message_target(seq) else {
            return false;
        };
        let note = self.msgs.find(seq).map(Message::line).unwrap_or_default();
        match target {
            Target::Field { editor, pointer } => self.open_editor(&editor, &pointer, note),
            Target::Machine => {
                self.ws.new_setup = false;
                self.left = crate::LeftTab::Setup;
                true
            }
            Target::Gcode { file, line } => {
                let Some(setup) = self.setup.clone() else {
                    return false;
                };
                if file >= self.program_files(&setup).len() {
                    return false;
                }
                self.set_gcode_line(file, line);
                self.bottom = BottomTab::Gcode;
                true
            }
            Target::Point(p) => {
                if self.ws.job.is_some()
                    && self.setup.is_some()
                    && (self.view_stale || self.view_setup != self.setup)
                {
                    self.refresh_view();
                }
                self.view.look_at(p)
            }
            Target::Verify(s) => {
                if !self.setups.contains(&s) {
                    return false;
                }
                self.setup = Some(s);
                self.bottom = BottomTab::Verify;
                true
            }
        }
    }

    /// Selects the item of `editor`, shows its editor and asks it to focus the field at
    /// `pointer`, marked with `note`.
    fn open_editor(&mut self, editor: &str, pointer: &str, note: String) -> bool {
        let Some(j) = self.ws.job.as_ref() else {
            return false;
        };
        let (kind, id) = editor.split_once(':').unwrap_or((editor, ""));
        match kind {
            "op" => {
                let Some((s, _)) = j.find_op(id) else {
                    return false;
                };
                self.setup = j
                    .setups()
                    .get(s)
                    .and_then(|x| x["id"].as_str())
                    .map(str::to_owned);
                self.ws.selection = Selection::Op(id.to_owned());
                self.left = crate::LeftTab::GeometryOps;
            }
            "new-op" => {
                if !matches!(self.ws.selection, Selection::NewOp(_)) {
                    return false;
                }
                self.left = crate::LeftTab::GeometryOps;
            }
            "setup" => {
                if j.setup_index(id).is_none() {
                    return false;
                }
                self.setup = Some(id.to_owned());
                self.ws.new_setup = false;
                self.left = crate::LeftTab::Setup;
            }
            "new-setup" => {
                if !self.ws.new_setup {
                    return false;
                }
                self.left = crate::LeftTab::Setup;
            }
            "part" => {
                if j.position("parts", id).is_none() {
                    return false;
                }
                self.ws.selection = Selection::Part(id.to_owned());
                self.left = crate::LeftTab::GeometryOps;
            }
            "tool" => {
                if j.position("tools", id).is_none() {
                    return false;
                }
                self.ws.tools_open = true;
                self.ws.tool_sel = Some(id.to_owned());
            }
            "new-tool" => {
                self.ws.tools_open = true;
                self.ws.tool_sel = None;
            }
            _ => return false,
        }
        self.ws.focus = (!pointer.is_empty()).then(|| crate::workspace::Focus {
            editor: editor.to_owned(),
            pointer: pointer.to_owned(),
            note,
        });
        true
    }

    /// The tab's badge: the current errors and warnings, in the colour of the worst; none
    /// while there are neither.
    pub(crate) fn messages_badge(&self) -> Option<theme::Badge> {
        let c = self.msgs.counts();
        let count = c.errors + c.warnings;
        (count > 0).then_some(theme::Badge {
            count,
            severity: if c.errors > 0 {
                theme::Severity::Error
            } else {
                theme::Severity::Warning
            },
        })
    }

    /// The tab's tooltip: the current messages by severity.
    pub(crate) fn messages_counts_text(&self) -> String {
        let c = self.msgs.counts();
        format!(
            "{} errors, {} warnings, {} notes",
            c.errors, c.warnings, c.info
        )
    }

    pub(crate) fn messages_ui(&mut self, ui: &mut Ui) {
        // The tab shows what the toast announces.
        self.msgs.dismiss_toast();
        let c = self.msgs.counts();
        let mut clear = false;
        ui.horizontal(|ui| {
            clear = ui
                .add_enabled(
                    !self.msgs.current.is_empty(),
                    ActionButton::new("Clear messages")
                        .icon(Icon::Remove)
                        .small(),
                )
                .on_hover_text("Move every message to Earlier")
                .clicked();
            theme::hint(
                ui,
                format!(
                    "{} errors, {} warnings, {} notes · {} earlier",
                    c.errors,
                    c.warnings,
                    c.info,
                    self.msgs.earlier.len()
                ),
            );
        });
        let mut locate = None;
        egui::ScrollArea::vertical()
            .id_salt("messages_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.msgs.current.is_empty() {
                    theme::hint(
                        ui,
                        "No messages: the errors and warnings of your actions show here",
                    );
                }
                let current = self.msgs.current.clone();
                for (sev, heading) in [
                    (Severity::Error, "Errors"),
                    (Severity::Warning, "Warnings"),
                    (Severity::Info, "Notes"),
                ] {
                    let tops: Vec<&Message> = current
                        .iter()
                        .filter(|m| m.part_of.is_none() && m.severity == sev)
                        .collect();
                    if tops.is_empty() {
                        continue;
                    }
                    let mut rows = |ui: &mut Ui| {
                        for m in &tops {
                            self.message_row(ui, m, false, &mut locate);
                            for child in current.iter().filter(|c| c.part_of == Some(m.seq)) {
                                ui.indent(("message_child", child.seq), |ui| {
                                    self.message_row(ui, child, false, &mut locate);
                                });
                            }
                        }
                    };
                    let heading = format!("{heading} ({})", tops.len());
                    if sev == Severity::Info {
                        egui::CollapsingHeader::new(heading)
                            .id_salt("messages_info")
                            .show(ui, rows);
                    } else {
                        theme::icon_text(
                            ui,
                            theme_severity(sev).icon(),
                            theme_severity(sev).color(),
                            heading,
                        );
                        rows(ui);
                    }
                }
                // Earlier messages, newest first.
                let earlier = self.msgs.earlier.clone();
                if !earlier.is_empty() || self.msgs.trimmed > 0 {
                    egui::CollapsingHeader::new(format!("Earlier ({})", earlier.len()))
                        .id_salt("messages_earlier")
                        .show(ui, |ui| {
                            if self.msgs.trimmed > 0 {
                                theme::hint(
                                    ui,
                                    format!(
                                        "{} older messages are no longer kept",
                                        self.msgs.trimmed
                                    ),
                                );
                            }
                            for m in earlier.iter().rev() {
                                self.message_row(ui, m, true, &mut locate);
                            }
                        });
                }
            });
        if clear {
            self.clear_messages();
        }
        if let Some(seq) = locate {
            self.locate_message(seq);
        }
    }

    /// One message as a notice in its severity's colour and icon; an earlier one (`dim`) in
    /// the hint colour.
    fn message_row(&self, ui: &mut Ui, m: &Message, dim: bool, locate: &mut Option<u64>) {
        let severity = theme_severity(m.severity);
        let color = if dim {
            theme::color::HINT
        } else {
            severity.color()
        };
        let x = m.explanation();
        let target = self.message_target(m.seq);
        theme::notice(ui, severity, |ui| {
            ui.horizontal(|ui| {
                let hint = match &target {
                    Some(Target::Field { .. }) => "Open its editor and the field it points to",
                    Some(Target::Machine) => "Show the machine in the Setup tab",
                    Some(Target::Gcode { .. }) => "Show its line in the G-code tab",
                    Some(Target::Point(_)) => "Centre the 3D view on its point",
                    Some(Target::Verify(_)) => "Show the findings in the Verify tab",
                    None => "It points at nothing the app can show",
                };
                let button = ActionButton::new("Locate").icon(Icon::Locate).small();
                if ui
                    .add_enabled(target.is_some(), button)
                    .on_hover_text(hint)
                    .on_disabled_hover_text(hint)
                    .clicked()
                {
                    *locate = Some(m.seq);
                }
                let sev = match m.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "note",
                };
                ui.colored_label(color, sev);
                let title = x.map_or(m.code.as_str(), |x| x.title);
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .color(theme::color::HEADING),
                );
                theme::hint(ui, format!("· {}", m.scope.label()));
            });
            ui.add(egui::Label::new(egui::RichText::new(m.line()).color(color)).wrap());
            match x {
                Some(x) => {
                    theme::hint(ui, format!("{} What to do: {}", x.meaning, x.action));
                }
                None => {
                    theme::hint(
                        ui,
                        format!(
                            "PathCraft has no explanation of {} yet; please report it",
                            m.code
                        ),
                    );
                }
            }
        });
        ui.add_space(theme::space::XS);
    }

    /// The toast for a new error, over the 3D view's top right corner, for a few seconds.
    pub(crate) fn toast_ui(&mut self, ctx: &egui::Context, area: egui::Rect) {
        if self.bottom == BottomTab::Messages {
            self.msgs.dismiss_toast();
        }
        let now = ctx.input(|i| i.time);
        let Some(left) = self.msgs.tick_toast(now) else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
        let Some(t) = self.msgs.toast().cloned() else {
            return;
        };
        let mut show = false;
        egui::Area::new(egui::Id::new("messages_toast"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(area.right_top() + egui::vec2(-8.0, 40.0))
            .show(ctx, |ui| {
                // Opaque under the notice's tint: the toast sits over the 3D view.
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        theme::notice(ui, theme::Severity::Error, |ui| {
                            let title = format!("Error: {}", t.title);
                            ui.label(
                                egui::RichText::new(title)
                                    .strong()
                                    .color(theme::Severity::Error.color()),
                            );
                            let short: String = t.text.chars().take(120).collect();
                            let more = if t.text.chars().count() > 120 {
                                "…"
                            } else {
                                ""
                            };
                            ui.add(egui::Label::new(format!("{short}{more}")).wrap());
                            show = ui
                                .add(ActionButton::new("Show messages").primary().small())
                                .clicked();
                        });
                    });
            });
        if show {
            self.bottom = BottomTab::Messages;
            self.msgs.dismiss_toast();
        }
    }

    /// The Messages tab for the control channel's `ui.state`.
    pub(crate) fn messages_state(&self) -> Value {
        let one = |m: &Message| {
            let x = m.explanation();
            json!({
                "seq": m.seq,
                "severity": m.severity,
                "code": m.code,
                "message": m.text,
                "location": m.location,
                "place": m.location.as_ref().map(location_text),
                "field": m.field.as_ref().map(|(e, p)| json!({ "editor": e, "pointer": p })),
                "scope": m.scope.label(),
                "command": m.command,
                "part_of": m.part_of,
                "title": x.map(|x| x.title),
                "meaning": x.map(|x| x.meaning),
                "action": x.map(|x| x.action),
                "locatable": self.message_target(m.seq).is_some(),
            })
        };
        let c = self.msgs.counts();
        json!({
            "counts": { "errors": c.errors, "warnings": c.warnings, "info": c.info },
            "current": self.msgs.current.iter().map(one).collect::<Vec<_>>(),
            "earlier": self.msgs.earlier.iter().map(one).collect::<Vec<_>>(),
            "earlier_trimmed": self.msgs.trimmed,
            "toast": self.msgs.toast.as_ref().map(|t| json!({ "seq": t.seq, "title": t.title, "message": t.text })),
        })
    }
}

/// The theme's severity of a message's.
fn theme_severity(s: Severity) -> theme::Severity {
    match s {
        Severity::Error => theme::Severity::Error,
        Severity::Warning => theme::Severity::Warning,
        Severity::Info => theme::Severity::Info,
    }
}

#[cfg(test)]
mod tests;
