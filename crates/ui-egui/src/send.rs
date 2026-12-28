//! *Send to machine* (M2k.1, D148, architecture §1): the verified program opened in the user's
//! own G-code sender in one step. PathCraft sends nothing to a machine itself.
//!
//! **The preference.** The sender's command line, with [`PLACEHOLDER`] where the program's file
//! goes (Preferences, Machines, [`SENDER`]; the preferences' `sender`). It is split into the
//! program and its arguments here, without a shell ([`split`]): words are separated by
//! whitespace; a word or part of one in double or single quotes keeps its spaces (a path with
//! spaces, on every system); a backslash is an ordinary character, so Windows paths are typed
//! as they are. The program comes first and holds no placeholder; at least one argument holds
//! it (`--open={file}` too). An unclosed quote, an empty program, a control character or a
//! line without the placeholder is an error shown at the preference, which is then not applied.
//! A line of whitespace alone is no sender (the default). Like every preference it never
//! changes a program (D120).
//!
//! **The button.** *Send to machine* stands in the ribbon's Job tab and in the Program's
//! inspector. It is enabled exactly when *Export G-code…* is, with Export's reason in its
//! tooltip when it is not ([`Shell::send_ready`]), and asks to recalculate a program out of
//! date first, as Export does (D61, [`crate::export::Via::Send`]).
//!
//! **The file.** A click writes the program through the same `job.run` with `output` that
//! Export runs ([`Shell::write_export`]'s command): the engine writes what the oracle passed,
//! byte for byte what Export writes, and the shell checks it is the program the G-code tab
//! shows. The file is in the app's cache folder ([`SendHost::folder`]), named as Export's save
//! dialog suggests ([`Shell::export_file_name`]); the next send overwrites it, and nothing
//! deletes it, since the sender may read it after PathCraft closes. Then the sender is started
//! directly ([`start_process`], `std::process::Command`, no shell), not waited for. A start
//! that fails (no such program, no permission) is an error with the system's own message, and
//! so is a program split into a file per tool change: the sender is given one file.
//!
//! **No other entry point** (D148): this is the desktop app's alone. No registry command, MCP
//! tool or control-channel method starts a program; the control channel runs registry commands
//! only ([`crate::control`]), and `job.run` writes a file and starts nothing.

use crate::Shell;
use crate::busy::Next;
use crate::busy::Run;
use crate::busy::Task;
use crate::messages::Scope;
use crate::messages::code;
use crate::status_bar::ExportBlock;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::process::Command;
use std::process::Stdio;

/// The button, in the ribbon and the Program's inspector.
pub const SEND: &str = "Send to machine";
/// The preference's row and field, by its accessibility label.
pub const SENDER: &str = "G-code sender";
/// Where the program's file goes in the sender's command line.
pub const PLACEHOLDER: &str = "{file}";

/// The front end's part of *Send to machine*: the cache folder the file is written to, and
/// starting the sender. The desktop app's starts the program with [`start_process`].
pub trait SendHost {
    /// The app's cache folder, absolute, made when it is not there yet; the error says why
    /// there is none.
    fn folder(&mut self) -> Result<String, String>;
    /// Starts `program` with `args`, directly (no shell), and does not wait for it; the error
    /// is the system's message.
    fn start(&mut self, program: &str, args: &[String]) -> Result<(), String> {
        start_process(program, args)
    }
}

/// Starts `program` with `args` without a shell and without waiting: its standard streams are
/// closed, and it is reaped on a thread of its own (without a thread it is left to the system
/// until the app ends). The error is the system's message, with the program's name.
pub fn start_process(program: &str, args: &[String]) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{program} could not be started: {e}"))?;
    let _ = std::thread::Builder::new()
        .name("gcode-sender".to_owned())
        .spawn(move || child.wait());
    Ok(())
}

/// The command line split into words, without a shell: whitespace separates words; text in
/// double or single quotes is kept as it is, spaces and the other quote included, and the
/// quotes are dropped (`"C:\Program Files\s.exe"`, `'my file'`, `--open="{file}"`); a
/// backslash is an ordinary character. `""` is an empty word. An unclosed quote is an error.
pub fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    // A word has started (an empty quoted word counts).
    let mut started = false;
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if let Some(q) = quote {
        return Err(format!("A quote ({q}) is not closed"));
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// The sender's program and its arguments for `file`: the line split ([`split`]) and every
/// [`PLACEHOLDER`] in the arguments replaced by `file`. Errors are the preference's: a line
/// too long or with a control character, an unclosed quote, no program, the placeholder in
/// the program or in no argument.
pub fn command(line: &str, file: &str) -> Result<(String, Vec<String>), String> {
    if line.len() > crate::prefs::MAX_PATH_BYTES {
        return Err(format!(
            "The command line is longer than {} bytes",
            crate::prefs::MAX_PATH_BYTES
        ));
    }
    if line.chars().any(char::is_control) {
        return Err("The command line holds a control character (a tab or a line break)".into());
    }
    let words = split(line)?;
    let Some((program, args)) = words.split_first() else {
        return Err("The command line is empty: give the sender's program first".to_owned());
    };
    if program.trim().is_empty() {
        return Err("The program, the command line's first word, is empty".to_owned());
    }
    if program.contains(PLACEHOLDER) {
        return Err(format!(
            "The program, the command line's first word, holds {PLACEHOLDER}: give the \
             sender's program first and {PLACEHOLDER} among its arguments"
        ));
    }
    if !args.iter().any(|a| a.contains(PLACEHOLDER)) {
        return Err(format!(
            "The command line has no {PLACEHOLDER}: put it where the sender takes the file, as \
             in: sender {PLACEHOLDER}"
        ));
    }
    let args = args.iter().map(|a| a.replace(PLACEHOLDER, file)).collect();
    Ok((program.clone(), args))
}

/// Whether `line` is a sender's command line [`command`] can use; the error says why not.
pub fn check(line: &str) -> Result<(), String> {
    command(line, "file.nc").map(|_| ())
}

/// Device names Windows reserves in every folder, whatever the extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `name` (the job's name, from the job file: hostile) as one file name and nothing else: path
/// separators, a drive's colon, the characters Windows refuses in a name and control
/// characters become `_`, as does a leading dot (no hidden file, no `..`); a Windows device
/// name gets a `_` before it; nothing left is `job.nc`.
pub fn file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if out.starts_with('.') {
        out.replace_range(..1, "_");
    }
    let stem = out.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        out.insert(0, '_');
    }
    if out.trim().is_empty() {
        return "job.nc".to_owned();
    }
    out
}

/// The path of the file `name` in the folder `dir` (absolute, as the host gave it): `name` is
/// made one file name ([`file_name`]), and the path is refused unless it is that name right in
/// `dir`.
fn in_folder(dir: &str, name: &str) -> Result<String, String> {
    let name = file_name(name);
    let folder = std::path::Path::new(dir);
    let path = folder.join(&name);
    let whole = std::path::Path::new(&name).file_name() == Some(std::ffi::OsStr::new(&name));
    if !whole || path.parent() != Some(folder) {
        return Err(format!(
            "the file name {name} would leave the cache folder {dir}; nothing was written"
        ));
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("the cache folder {dir} is no usable path"))
}

/// A send under way: the file and the sender's command for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sending {
    pub setup: String,
    /// The sha256 of the files the G-code tab shows, as Export checks them.
    pub shown: Vec<String>,
    pub path: String,
    pub program: String,
    pub args: Vec<String>,
}

/// What the shell keeps for *Send to machine*.
#[derive(Default)]
pub(crate) struct SendState {
    pub host: Option<Box<dyn SendHost>>,
    /// The last send: the file and the program started, or why nothing started.
    pub last: Option<Result<String, String>>,
}

impl Shell {
    /// The front end's cache folder and program start (M2k.1); without them *Send to machine*
    /// is disabled with the reason.
    pub fn with_send_host(mut self, host: Box<dyn SendHost>) -> Self {
        self.send.host = Some(host);
        self
    }

    /// The last send's outcome: the file and the program started, or why nothing was.
    pub fn last_send(&self) -> Option<&Result<String, String>> {
        self.send.last.as_ref()
    }

    /// Why *Send to machine* is disabled: exactly Export's lock (D57), and a front end that
    /// cannot write the file or start a program. A program out of date is allowed: the click
    /// asks to recalculate first (D61), as Export's does.
    pub fn send_ready(&self) -> Result<(), String> {
        if let Some(why) = self.export_lock() {
            return Err(format!("Export locked: {why}"));
        }
        if self.send.host.is_none() {
            return Err("This app cannot start a G-code sender".to_owned());
        }
        Ok(())
    }

    /// An error of the send under way: in the Messages tab and as its last outcome.
    fn send_error(&mut self, code: &str, text: String) {
        self.msgs
            .push(Severity::Error, code, text.clone(), None, None);
        self.send.last = Some(Err(text));
    }

    /// *Send to machine*: the selected setup's verified program to a file in the cache folder,
    /// and the user's sender started with it. Locked as Export is; a program out of date asks
    /// first (D61); no sender set is an error that opens the preferences at it.
    pub fn send_to_machine(&mut self) {
        let setup = self.setup.clone().unwrap_or_default();
        self.begin(Scope::Export(setup.clone()));
        if let Err(why) = self.send_ready() {
            let code = match self.export_lock() {
                Some(_) => code::EXPORT_LOCKED,
                None => code::NO_SENDER,
            };
            self.send_error(code, format!("Send to machine: {why}; nothing was sent"));
            return;
        }
        let Some(line) = self.prefs().sender.clone() else {
            self.send_error(
                code::NO_SENDER,
                format!(
                    "Send to machine: no G-code sender is set; set its command line in \
                     Preferences, Machines, {SENDER}, with {PLACEHOLDER} where the file goes"
                ),
            );
            self.open_prefs_at(crate::prefs::groups::Group::Machines);
            return;
        };
        if let Err(e) = check(&line) {
            self.send_error(
                code::NO_SENDER,
                format!("Send to machine: the {SENDER} preference cannot be used: {e}"),
            );
            self.open_prefs_at(crate::prefs::groups::Group::Machines);
            return;
        }
        if let Some(ExportBlock::OutOfDate(why)) = self.export_block() {
            self.ask_recalculate(setup, why, crate::export::Via::Send);
            return;
        }
        self.write_send(&setup);
    }

    /// The program of `setup`, current and passed, written for the sender: `job.run` with
    /// `output` in the cache folder, as Export writes it; the sender starts once it is written
    /// and checked ([`Shell::send_written`]).
    pub(crate) fn write_send(&mut self, setup: &str) {
        let Some(line) = self.prefs().sender.clone() else {
            self.send_error(
                code::NO_SENDER,
                "Send to machine: no G-code sender is set; nothing was sent".to_owned(),
            );
            return;
        };
        let folder = match self.send.host.as_mut().map(|h| h.folder()) {
            Some(Ok(dir)) => dir,
            Some(Err(e)) => {
                self.send_error(
                    code::NO_SENDER,
                    format!("Send to machine: no cache folder to write the file to: {e}"),
                );
                return;
            }
            None => {
                self.send_error(
                    code::NO_SENDER,
                    "Send to machine: this app cannot start a G-code sender".to_owned(),
                );
                return;
            }
        };
        let name = self
            .export_file_name()
            .unwrap_or_else(|| "job.nc".to_owned());
        let path = match in_folder(&folder, &name) {
            Ok(p) => p,
            Err(e) => {
                self.send_error(code::NO_SENDER, format!("Send to machine: {e}"));
                return;
            }
        };
        let (program, args) = match command(&line, &path) {
            Ok(c) => c,
            Err(e) => {
                self.send_error(
                    code::NO_SENDER,
                    format!("Send to machine: the {SENDER} preference cannot be used: {e}"),
                );
                return;
            }
        };
        let shown = self.shown_files(setup);
        let params = json!({ "session": true, "setup": setup, "output": path });
        let doing = format!("Writing {} for the G-code sender", self.setup_words(setup));
        self.drive(Next::Run(Run {
            id: "job.run".to_owned(),
            params,
            doing,
            then: Task::Send(Box::new(Sending {
                setup: setup.to_owned(),
                shown,
                path,
                program,
                args,
            })),
        }));
    }

    /// Applies the send's `job.run` result: the file written and checked against the program
    /// the G-code tab shows, then the sender started with it. Nothing starts for a file that
    /// differs, for a program of several files, or when nothing was written.
    pub(crate) fn send_written(
        &mut self,
        s: Sending,
        result: Result<Value, pathcraft_engine::CommandError>,
    ) {
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                self.msgs.error(&e, "job.run");
                self.send.last = Some(Err(format!(
                    "Send to machine failed: {}: {}; nothing was written or started",
                    e.code, e.message
                )));
                return;
            }
        };
        self.msgs.diagnostics(&v, "job.run");
        let files = v["value"]["files"].as_array().cloned().unwrap_or_default();
        let written: Vec<String> = files
            .iter()
            .map(|f| f["sha256"].as_str().unwrap_or_default().to_owned())
            .collect();
        let paths: Vec<&str> = files
            .iter()
            .map(|f| f["path"].as_str().unwrap_or_default())
            .collect();
        if files.is_empty() {
            self.send_error(
                code::SEND_FAILED,
                "Send to machine: job.run wrote no file; the sender was not started".to_owned(),
            );
            return;
        }
        if written != s.shown {
            // Cannot happen while the pipeline is deterministic; never silent if it does.
            self.send_error(
                code::EXPORT_MISMATCH,
                format!(
                    "Send to machine wrote {}, but it differs from the program the G-code tab \
                     shows; the sender was not started: Calculate again and compare",
                    paths.join(", ")
                ),
            );
            return;
        }
        if paths != [s.path.as_str()] {
            self.send_error(
                code::SEND_FAILED,
                format!(
                    "Send to machine wrote {} files, one per tool change ({}); the sender \
                     takes one file, so it was not started: open them in the sender in this \
                     order",
                    paths.len(),
                    paths.join(", ")
                ),
            );
            return;
        }
        let started = match self.send.host.as_mut() {
            Some(h) => h.start(&s.program, &s.args),
            None => Err("this app cannot start a program".to_owned()),
        };
        match started {
            Ok(()) => {
                let text = format!(
                    "Sent {} to the G-code sender: started {} with {}",
                    self.setup_words(&s.setup),
                    s.program,
                    s.path
                );
                self.msgs
                    .push(Severity::Info, code::SENT, text.clone(), None, None);
                self.send.last = Some(Ok(text));
            }
            Err(e) => self.send_error(
                code::SEND_FAILED,
                format!(
                    "Send to machine wrote {}, but the G-code sender did not start: {e}",
                    s.path
                ),
            ),
        }
        self.repaint = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        split(line).unwrap()
    }

    /// Words split at whitespace; quotes keep spaces and are dropped; backslashes are kept.
    #[test]
    fn the_command_line_splits_without_a_shell() {
        assert_eq!(words("sender {file}"), ["sender", "{file}"]);
        assert_eq!(
            words("  sender\t --open  {file} "),
            ["sender", "--open", "{file}"]
        );
        assert_eq!(
            words(r#""C:\Program Files\Sender\sender.exe" "{file}""#),
            [r"C:\Program Files\Sender\sender.exe", "{file}"]
        );
        assert_eq!(
            words("'/Applications/My Sender.app/Contents/MacOS/sender' -f {file}"),
            [
                "/Applications/My Sender.app/Contents/MacOS/sender",
                "-f",
                "{file}"
            ]
        );
        assert_eq!(
            words(r#"/opt/my\ sender --open="{file}" 'it''s'"#),
            [r"/opt/my\", "sender", "--open={file}", "its"]
        );
        assert_eq!(words(r#"s "a 'b' c" ''"#), ["s", "a 'b' c", ""]);
        assert_eq!(words("   "), Vec::<String>::new());
        assert!(split(r#"s "{file}"#).unwrap_err().contains("not closed"));
        assert!(split("s '{file}").unwrap_err().contains("not closed"));
    }

    /// The placeholder goes in every argument that holds it, spaces in the file included.
    #[test]
    fn the_file_goes_where_the_placeholder_is() {
        let file = "/home/me/.cache/pathcraft/my job.nc";
        assert_eq!(
            command(
                r#""/opt/my sender/run" --port 1 --open={file} {file}"#,
                file
            )
            .unwrap(),
            (
                "/opt/my sender/run".to_owned(),
                vec![
                    "--port".to_owned(),
                    "1".to_owned(),
                    format!("--open={file}"),
                    file.to_owned()
                ]
            )
        );
    }

    /// A line without the placeholder, an empty one, one with the placeholder as its program,
    /// an unclosed quote or a control character is the preference's error.
    #[test]
    fn a_line_the_sender_cannot_use_is_an_error() {
        assert!(check("sender").unwrap_err().contains("has no {file}"));
        assert!(
            check("sender --open file.nc")
                .unwrap_err()
                .contains("has no {file}")
        );
        assert!(check("").unwrap_err().contains("is empty"));
        assert!(check(r#""" {file}"#).unwrap_err().contains("program"));
        assert!(check("{file}").unwrap_err().contains("holds {file}"));
        assert!(
            check(r#""sender {file}"#)
                .unwrap_err()
                .contains("not closed")
        );
        assert!(check("sender\n{file}").unwrap_err().contains("control"));
        let long = format!(
            "sender {PLACEHOLDER} {}",
            "x".repeat(crate::prefs::MAX_PATH_BYTES)
        );
        assert!(check(&long).unwrap_err().contains("longer"));
        assert_eq!(check("sender {file}"), Ok(()));
    }

    /// The job's name is hostile: a name that climbs out of the folder, an absolute path, a
    /// name with separators, a drive, a device or a hidden file stays one file right in the
    /// cache folder.
    #[test]
    fn the_file_stays_in_the_cache_folder() {
        let dir = if cfg!(windows) {
            r"C:\cache\pathcraft"
        } else {
            "/cache/pathcraft"
        };
        let sep = std::path::MAIN_SEPARATOR;
        for (name, file) in [
            (
                "../../../home/me/gcode/fixture.nc",
                "_._.._.._home_me_gcode_fixture.nc",
            ),
            ("/home/me/gcode/fixture.nc", "_home_me_gcode_fixture.nc"),
            (r"C:\gcode\fixture.nc", "C__gcode_fixture.nc"),
            ("a/b.nc", "a_b.nc"),
            ("..", "_."),
            (".hidden.nc", "_hidden.nc"),
            ("NUL.nc", "_NUL.nc"),
            ("con", "_con"),
            ("tab\tname.nc", "tab_name.nc"),
            ("", "job.nc"),
            ("block-top.nc", "block-top.nc"),
        ] {
            assert_eq!(file_name(name), file, "{name}");
            let path = in_folder(dir, name).unwrap();
            assert_eq!(path, format!("{dir}{sep}{file}"), "{name}");
            let p = std::path::Path::new(&path);
            assert_eq!(p.parent(), Some(std::path::Path::new(dir)), "{name}");
        }
    }

    /// A program that is not there is an error with the system's message, and nothing panics.
    #[test]
    fn a_missing_program_is_the_systems_error() {
        let e = start_process("pathcraft-no-such-sender-program", &["x".to_owned()]).unwrap_err();
        assert!(
            e.starts_with("pathcraft-no-such-sender-program could not be started: "),
            "{e}"
        );
        assert!(e.len() > "pathcraft-no-such-sender-program could not be started: ".len());
    }
}
