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

/// What the Messages tab says while it has no message.
pub(crate) const NO_MESSAGES: &str =
    "No messages: the errors and warnings of your actions show here";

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
    /// Export is locked (not calculated, failed verification), or a recalculation before an
    /// export did not pass (D61).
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
    /// A machine could not be stored in the machine library (M2n.1).
    pub const MACHINE_NOT_SAVED: &str = "machine_not_saved";
    /// A machine was stored in the machine library (M2n.1).
    pub const MACHINE_SAVED: &str = "machine_saved";
    /// A machine of the user's own was removed from the machine library (M2n.1).
    pub const MACHINE_REMOVED: &str = "machine_removed";
    /// PathCraft stays open while the machine library has edits that are not applied (M2n.1).
    pub const MACHINE_EDITS_OPEN: &str = "machine_edits_open";
    /// The open job's linked tools were refreshed from their tool libraries (M2i.7).
    pub const TOOLS_REFRESHED: &str = "tools_refreshed";
    /// A part joined a job of one part, and the operations that named no part took the
    /// existing part's id in the same edit (M2m.1).
    pub const OPS_NAME_PART: &str = "ops_name_part";
    /// An imported tool library holds laser heads, which an import leaves out (M5.10).
    pub const LASERS_NOT_IMPORTED: &str = "lasers_not_imported";
    /// A required editor field is empty; nothing was sent (headline "Required: <field>").
    pub const REQUIRED_FIELD: &str = "required_field";
    /// One apply of an editor found several fields empty or not readable; each is listed
    /// under this one message.
    pub const FIELDS_TO_FIX: &str = "fields_to_fix";
    /// A part lies (partly) outside its setup's stock: a notice, the job stays valid (D59,
    /// M2b.16).
    pub const PART_OUTSIDE_STOCK: &str = "part_outside_stock";
    /// A setup's stock is larger than the machine's travel: a notice (D59, M2b.16).
    pub const STOCK_OVER_TRAVEL: &str = "stock_over_travel";
    /// A placement preset could not work out the part's new place (M2b.16).
    /// The panel layout could not be stored (M2b.9).
    pub const LAYOUT_NOT_SAVED: &str = "layout_not_saved";
    /// The file manager could not show the folder of exported files (M2b.23).
    pub const SHOW_FOLDER_FAILED: &str = "show_folder_failed";
    /// The preferences could not be stored (M2c.4).
    pub const PREFS_NOT_SAVED: &str = "prefs_not_saved";
    /// A command or an action that runs one was asked for while a long command runs; it did
    /// not run (M2e.8).
    pub const COMMAND_RUNNING: &str = "command_running";
    /// Copies of the parts were placed on the stock (M5.20): how many, how far apart, the seed.
    pub const NESTED: &str = "nested";
    /// No flat end mill of the job clears a flat-bottom carving's floor (M5.8,
    /// `editors::floor_clearing`): none leaves every region of the drawing cut, or none is
    /// smaller than the clearing pocket's for the corners.
    pub const NO_FLOOR_TOOL: &str = "no_floor_tool";
    /// The open job could not be autosaved (M2i.10).
    pub const AUTOSAVE_FAILED: &str = "autosave_failed";
    /// An autosave file offered for recovery did not open (M2i.10).
    pub const RECOVERY_FAILED: &str = "recovery_failed";
    /// *Send to machine* (M2k.1, D148) has no G-code sender to start: the preference is not
    /// set, or the app has no cache folder or cannot start programs.
    pub const NO_SENDER: &str = "no_sender";
    /// *Send to machine* wrote the file, but the G-code sender did not start, or the file is
    /// not the one program it can be given (M2k.1).
    pub const SEND_FAILED: &str = "send_failed";
    /// *Send to machine* started the G-code sender with the program's file (M2k.1).
    pub const SENT: &str = "sent";

    pub const ALL: [&str; 42] = [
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
        MACHINE_NOT_SAVED,
        MACHINE_SAVED,
        MACHINE_REMOVED,
        MACHINE_EDITS_OPEN,
        TOOLS_REFRESHED,
        OPS_NAME_PART,
        LASERS_NOT_IMPORTED,
        REQUIRED_FIELD,
        FIELDS_TO_FIX,
        PART_OUTSIDE_STOCK,
        STOCK_OVER_TRAVEL,
        LAYOUT_NOT_SAVED,
        SHOW_FOLDER_FAILED,
        PREFS_NOT_SAVED,
        COMMAND_RUNNING,
        NESTED,
        NO_FLOOR_TOOL,
        AUTOSAVE_FAILED,
        RECOVERY_FAILED,
        NO_SENDER,
        SEND_FAILED,
        SENT,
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
        "Value not readable",
        "The text in the field is not a number, a whole number or one of the choices, so nothing \
         was sent.",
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
        "Only a program that passed verification for the job as it is now can be exported, and \
         this one has not: it is not calculated, or its verification failed (also when Export \
         recalculated it first).",
        "Calculate it and fix the problems its findings name.",
    ),
    ui(
        code::NO_OUTPUT_PATH,
        "No output file",
        "Export needs the path of the file to write.",
        "Choose the output file with Export G-code… in the program bar under the 3D view.",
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
        "No stock and origin yet",
        "The 3D view shows the part on its stock, and the job has no stock and coordinate \
         origin yet.",
        "Choose them: the job tree's next step, or Add setup in the Job tab.",
    ),
    ui(
        code::NO_FILE_DIALOG,
        "No file dialog",
        "This front end has no native file dialog, so a file cannot be picked from one.",
        "Drop the file onto the window, or open it from Open recent.",
    ),
    ui(
        code::FILE_DIALOG_FAILED,
        "File dialog failed",
        "The system's file dialog could not be shown, or it answered with a path that cannot \
         be used (not absolute); nothing was opened or saved.",
        "Type the file's path into the prompt that opens, or drop the file onto the window; on \
         Linux, check that a desktop portal or zenity is installed.",
    ),
    ui(
        code::UNKNOWN_FILE_TYPE,
        "File type not supported",
        "PathCraft opens job files (.json) and imports STL, 3MF, STEP (.step, .stp), DXF and SVG \
         parts; this file's ending is none of them.",
        "Export the file in one of these formats, or give it its right ending.",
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
    ui(
        code::MACHINE_NOT_SAVED,
        "Machine not saved",
        "The machine could not be stored in your machine library: its id is that of a \
         machine that is not yours to change (a built-in one), or its file could not be \
         written to PathCraft's settings. The library is as it was, and so is the job.",
        "Give the machine an id of its own, or check that the configuration directory \
         (PATHCRAFT_CONFIG_DIR, else the platform's) exists and can be written; then apply \
         again.",
    ),
    ui(
        code::MACHINE_SAVED,
        "Machine saved",
        "The machine is in your machine library, in the configuration directory's machines \
         folder, and jobs can name it. A job open on it is calculated again, since its \
         programs were written for the machine as it was.",
        "Nothing to do.",
    ),
    ui(
        code::MACHINE_REMOVED,
        "Machine removed",
        "The machine is out of your machine library. Its file in the configuration \
         directory's machines folder was renamed, not deleted, so PathCraft no longer reads \
         it. Jobs that name the machine cannot be calculated until it is back or they are on \
         another machine.",
        "Nothing to do. To put it back, give the file its .json name again and start PathCraft.",
    ),
    ui(
        code::MACHINE_EDITS_OPEN,
        "The machine library has edits that are not applied",
        "PathCraft was asked to close while a machine in the machine library's window has \
         values that were typed and not applied. Closing would drop them, so PathCraft stays \
         open.",
        "In the machine library's window, apply the machine or reset it, then close.",
    ),
    ui(
        code::TOOLS_REFRESHED,
        "Tools refreshed from their libraries",
        "Tools of the job that come from a tool library took the values their library tools \
         have now; the messages before this one name each tool and value. The job plans \
         from its own copies, so nothing changes without this refresh, and the job's file \
         is not written until you save.",
        "Check the changes and calculate the job again. Undo takes the whole refresh back; \
         Detach from library in a tool's inspector keeps a tool as the job's alone.",
    ),
    ui(
        code::OPS_NAME_PART,
        "Operations name their part",
        "An operation that names no part works on the job's only part. A second part was \
         imported, so those operations now name the part they worked on, in the same edit as \
         the import; what they cut does not change.",
        "Nothing to do. To cut the new part, choose it in an operation's Part field. Undo \
         takes the import and the names back together.",
    ),
    ui(
        code::LASERS_NOT_IMPORTED,
        "Laser heads not imported",
        "The imported tool library holds laser heads. An import takes a file's cutting tools \
         only, so its lasers were left out; the lasers your own library holds are kept.",
        "To use the file's lasers, add them to your library file's `lasers` list by hand.",
    ),
    ui(
        code::REQUIRED_FIELD,
        "Required field empty",
        "The field needs a value or a choice before the change can be applied, so nothing was \
         sent.",
        "Fill in the marked field and apply again.",
    ),
    ui(
        code::FIELDS_TO_FIX,
        "Fields to fill in or correct",
        "Some fields of the editor are empty or do not read as their kind of value, so nothing \
         was sent; each is listed below and marked beside its field.",
        "Fill in or correct the marked fields and apply again.",
    ),
    ui(
        code::PART_OUTSIDE_STOCK,
        "Part outside the stock",
        "The part, as it is placed, does not lie wholly inside the stock of the selected setup, \
         so the program cuts air or the part is not where the material is. This is a notice: \
         the job stays valid, and verification still judges what the program does.",
        "Place the part on the stock: select it, choose its anchor in its inspector and use \
         Align with stock (the Geometry tab's Align opens it), or check its move and the stock's \
         size.",
    ),
    ui(
        code::STOCK_OVER_TRAVEL,
        "Stock larger than the machine's travel",
        "The stock of the selected setup is longer along one of the machine's axes than that \
         axis can travel, so the tool cannot reach all of it in one setup. This is a notice: \
         the job stays valid, and verification still checks every move against the machine's \
         limits.",
        "Check the stock's size and the machine; cut the part in several setups or on a larger \
         machine.",
    ),
    ui(
        code::LAYOUT_NOT_SAVED,
        "Panel layout not saved",
        "A panel was collapsed, expanded or resized, but the panel layout could not be \
         written to the settings; the panels stay as they are until PathCraft closes.",
        "Check that PathCraft's settings directory (in the user's configuration directory) can be written.",
    ),
    ui(
        code::SHOW_FOLDER_FAILED,
        "Folder not shown",
        "The file manager could not open the folder the exported files are in (the message \
         says why). The files are written all the same.",
        "Open the folder named in the message yourself.",
    ),
    ui(
        code::PREFS_NOT_SAVED,
        "Preferences not saved",
        "The preferences were applied, but they could not be written to the settings; they \
         stay in force until PathCraft closes.",
        "Check that PathCraft's settings directory (in the user's configuration directory) can be written.",
    ),
    ui(
        code::COMMAND_RUNNING,
        "Waiting for a command",
        "A long command (a calculation, an export or opening a playback) was running, so this \
         action ran nothing: PathCraft runs one command at a time, in order.",
        "Wait until the command named at the top right is done, then try again.",
    ),
    ui(
        code::NESTED,
        "Parts nested",
        "Copies of the parts were placed on the stock by the nesting search and stored in the \
         job as one change: the message says how many, the least distance kept between them \
         (the largest tool's diameter plus the gap), the closest they came and the seed.",
        "Calculate to machine every copy where it lies; Undo takes the nest back. Nest again \
         with another seed or more attempts for another layout.",
    ),
    ui(
        code::NO_FLOOR_TOOL,
        "No end mill for the floor",
        "A floor pocket button of a flat-bottom V-carving opened nothing: Add clearing pocket \
         tried the job's flat end mills from the largest down and each leaves a region of the \
         drawing uncut (narrower than the tool plus the allowance), or the job has no flat end \
         mill (for Add corner pocket, none smaller than the clearing pocket's).",
        "Add a smaller flat end mill to the job (Add tool, or from your tool library), or add \
         the pocket yourself with Add pocket.",
    ),
    ui(
        code::AUTOSAVE_FAILED,
        "Not autosaved",
        "The open job's unsaved edits could not be written aside for recovery after a crash \
         (the message says why). The job itself is as it was.",
        "Save the job to keep its edits, and check that PathCraft's settings directory can be \
         written.",
    ),
    ui(
        code::RECOVERY_FAILED,
        "Not recovered",
        "An autosave file a PathCraft that did not close left behind holds a job that does not \
         open (the message before it says why). The file is kept aside under the name the \
         message gives and is not offered again.",
        "Open the kept file in a text editor to copy what you need, or delete it.",
    ),
    ui(
        code::NO_SENDER,
        "No G-code sender",
        "Send to machine starts your own G-code sender with the program, but there is none to \
         start: its command line is not set in the preferences, or this app cannot write the \
         file or start a program (the message says which). Nothing was written or started.",
        "Set the sender's command line under Preferences, Machines, G-code sender, with {file} \
         where the program's file goes; or use Export G-code… and open the file in the sender.",
    ),
    ui(
        code::SEND_FAILED,
        "Sender not started",
        "Send to machine wrote the verified program to its file in the cache folder, but the \
         G-code sender could not be started (the message gives the system's reason), or the \
         program is several files, one per tool change, and the sender takes one.",
        "Check the program in the sender's command line under Preferences, Machines, G-code \
         sender; or open the file the message names in the sender yourself.",
    ),
    ui(
        code::SENT,
        "Sent to the sender",
        "Send to machine wrote the verified program, byte for byte as Export writes it, to the \
         file the message names and started your G-code sender with it. PathCraft does not \
         talk to the machine: the sender does.",
        "Run the program from the sender.",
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
    /// The notices of the selected setup (D59, M2b.16): no action's; worked out again
    /// whenever the 3D view loads, they stay while their condition stands.
    Notice,
}

impl Shell {
    /// What a message card says it came from: [`Scope::label`], without the setup while it
    /// is quiet (M2c.10). The folded details and `ui.state` keep the setup's id.
    pub(crate) fn scope_label(&self, scope: &Scope) -> String {
        if !self.quiet_setup() {
            return scope.label();
        }
        match scope {
            Scope::Calc(_) => "calculation".to_owned(),
            Scope::Export(_) => "export".to_owned(),
            Scope::Edit(key) if key.starts_with("setup:") || key == "new-setup" => {
                "properties".to_owned()
            }
            Scope::Edit(key) if key.starts_with("nest:") => "nesting".to_owned(),
            _ => scope.label(),
        }
    }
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
            Scope::Notice => "placement notice".to_owned(),
            Scope::Edit(key) => match key.split_once(':') {
                Some(("op", id)) => format!("operation {id}"),
                Some(("setup", id)) => format!("setup {id}"),
                Some(("part", id)) => format!("part {id}"),
                Some(("tool", id)) => format!("tool {id}"),
                Some(("nest", id)) => format!("nesting of setup {id}"),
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
    /// A headline the shell wrote for this message ("Required: Tool"), in place of its code's
    /// title.
    pub headline: Option<String>,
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

    /// What happened, in a few plain words: the shell's own headline, else the title of the
    /// code's explanation (the code itself for one without).
    pub fn headline(&self) -> String {
        match (&self.headline, self.explanation()) {
            (Some(h), _) => h.clone(),
            (None, Some(x)) => x.title.to_owned(),
            (None, None) => self.code.clone(),
        }
    }

    /// Why, in plain words: the message itself when it is plain, rounded for display, else
    /// the meaning of its code ([`pathcraft_engine::explain::cause`]).
    pub fn cause(&self) -> String {
        pathcraft_engine::explain::cause(self.explanation(), &self.text)
    }

    /// The folded details: everything the headline and cause leave out, so nothing is lost
    /// (golden rule 2): the code, the command, where it points, the message as reported and,
    /// when the cause is the message, the meaning of its code.
    pub fn details(&self) -> Vec<String> {
        let x = self.explanation();
        let mut lines = vec![self.line()];
        let mut origin = format!("code {}", self.code);
        if let Some(c) = &self.command {
            origin.push_str(&format!(" · command {c}"));
        }
        origin.push_str(&format!(" · {}", self.scope.label()));
        lines.push(origin);
        if let Some((editor, pointer)) = &self.field {
            lines.push(format!("field {pointer} of editor {editor}"));
        }
        if let Some(x) = x
            && self.cause() != x.meaning
        {
            lines.push(x.meaning.to_owned());
        }
        if x.is_none() {
            lines.push(format!(
                "PathCraft has no explanation of {} yet; please report it",
                self.code
            ));
        }
        lines
    }

    /// What to do, in plain words.
    pub fn action(&self) -> Option<&'static str> {
        self.explanation().map(|x| x.action)
    }
}

/// Current messages by severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub info: usize,
}

/// The short note for a new error: its root cause first (the first problem listed with it, if
/// any), in plain words.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    /// The error it announces.
    pub seq: u64,
    /// The headline and the cause of the root cause.
    pub title: String,
    pub text: String,
    /// The other problems listed with the error.
    pub more: usize,
    /// When it was first shown (the UI's clock); `None` until then.
    pub since: Option<f64>,
}

/// Where a message points, for click-to-locate.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// An editor (its key, as in [`Scope::Edit`]) and a field in it (a pointer into the value
    /// it edits; empty for the editor itself).
    Field { editor: String, pointer: String },
    /// The machine choice, in the inspector of the job tree's machine node.
    Machine,
    /// A line (1-based) of a file (an index into the selected setup's files) in the G-code tab.
    Gcode { file: usize, line: usize },
    /// A point in the setup's workpiece frame, in the 3D view.
    Point([f64; 3]),
    /// The findings of a setup's calculation in the Verify tab.
    Verify(String),
    /// Curves of a drawing and places on them, in the 3D view ([`crate::crossings`]).
    Curves(crate::view3d::shown::ShownCurves),
    /// An operation's outer contours offered in place of its regions: the prompt that shows
    /// the change first ([`crate::crossings`]).
    Reselect(crate::crossings::Reselect),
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
            .partition(|m| m.seq >= start || matches!(m.scope, Scope::Start | Scope::Notice));
        self.current = keep;
        self.retire(go);
    }

    /// The notices that stand now (D59, M2b.16), each a warning of [`Scope::Notice`] with its
    /// code, text and place: they replace the notices shown, which move to *Earlier* unless
    /// they are the same. They belong to no action: the action under way keeps its count, and
    /// a notice never shows a toast.
    pub fn set_notices(&mut self, notices: Vec<(&str, String, Location)>) {
        let shown: Vec<(&str, &str, Option<&Location>)> = self
            .current
            .iter()
            .filter(|m| m.scope == Scope::Notice)
            .map(|m| (m.code.as_str(), m.text.as_str(), m.location.as_ref()))
            .collect();
        let wanted: Vec<(&str, &str, Option<&Location>)> = notices
            .iter()
            .map(|(c, t, l)| (*c, t.as_str(), Some(l)))
            .collect();
        if shown == wanted {
            return;
        }
        let (go, keep): (Vec<Message>, Vec<Message>) = std::mem::take(&mut self.current)
            .into_iter()
            .partition(|m| m.scope == Scope::Notice);
        self.current = keep;
        self.retire(go);
        for (code, text, location) in notices {
            self.add(Message {
                seq: 0,
                severity: Severity::Warning,
                code: code.to_owned(),
                text,
                location: Some(location),
                field: None,
                scope: Scope::Notice,
                command: None,
                part_of: None,
                headline: None,
            });
        }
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
                        headline: None,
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
            headline: None,
        }))
    }

    fn add(&mut self, mut m: Message) -> u64 {
        m.seq = self.next;
        self.next = self.next.saturating_add(1);
        let announce = m.severity == Severity::Error && m.part_of.is_none();
        let listed = m.part_of.is_some() && m.part_of == self.toast.as_ref().map(|t| t.seq);
        let seq = m.seq;
        self.current.push(m);
        if announce {
            self.toast = Some(Toast {
                seq,
                title: String::new(),
                text: String::new(),
                more: 0,
                since: None,
            });
        }
        if announce || listed {
            self.refresh_toast();
        }
        seq
    }

    /// The toast's words, from the root cause of the error it announces ([`Messages::root`]).
    fn refresh_toast(&mut self) {
        let Some(seq) = self.toast.as_ref().map(|t| t.seq) else {
            return;
        };
        let listed = self.children(seq).count();
        let Some(root) = self.root(seq) else {
            return;
        };
        let (title, text) = (root.headline(), root.cause());
        if let Some(t) = &mut self.toast {
            t.title = title;
            t.text = text;
            t.more = listed.saturating_sub(1);
        }
    }

    /// The newest error of the current messages that is listed under no other (the one a
    /// toast announces), by its `seq`.
    pub fn newest_error(&self) -> Option<u64> {
        self.current
            .iter()
            .filter(|m| m.severity == Severity::Error && m.part_of.is_none())
            .map(|m| m.seq)
            .max()
    }

    /// The current messages listed under error `seq`, in order.
    pub fn children(&self, seq: u64) -> impl Iterator<Item = &Message> {
        self.current.iter().filter(move |m| m.part_of == Some(seq))
    }

    /// The root cause of current message `seq`: the first problem listed under it, or the
    /// message itself (M2b.11: the most specific message first, not a summary such as "the
    /// edit is rejected").
    pub fn root(&self, seq: u64) -> Option<&Message> {
        self.children(seq)
            .next()
            .or_else(|| self.current.iter().find(|m| m.seq == seq))
    }

    /// A field problem of an editor (the shell's own), listed under `part_of` when given: an
    /// empty required field (`required`, the field's label) is `required_field` with the
    /// headline "Required: <label>", any other `invalid_field`.
    pub fn field(
        &mut self,
        editor: &str,
        pointer: &str,
        text: impl Into<String>,
        required: Option<&str>,
        part_of: Option<u64>,
    ) {
        let code = match required {
            Some(_) => code::REQUIRED_FIELD,
            None => code::INVALID_FIELD,
        };
        let Some(seq) = self.push_in(Severity::Error, code, text.into(), None, None, part_of)
        else {
            return;
        };
        if let Some(m) = self.current.iter_mut().find(|m| m.seq == seq) {
            m.field = Some((editor.to_owned(), pointer.to_owned()));
            m.headline = required.map(|label| format!("Required: {label}"));
        }
        self.refresh_toast();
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

    /// Every message kept, the current ones first.
    pub fn all(&self) -> impl Iterator<Item = &Message> {
        self.current.iter().chain(&self.earlier)
    }

    pub fn find(&self, seq: u64) -> Option<&Message> {
        self.current
            .iter()
            .chain(&self.earlier)
            .find(|m| m.seq == seq)
    }

    /// The current messages by severity, each problem once: an error with problems listed
    /// under it is their summary and counts through them (M2b.11, the root cause first).
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        let summaries: std::collections::BTreeSet<u64> =
            self.current.iter().filter_map(|m| m.part_of).collect();
        for m in self.current.iter().filter(|m| !summaries.contains(&m.seq)) {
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
        // Curves that cross are shown in the 3D view, before the field their error is at;
        // the other selection offered with them opens its prompt.
        if let Some(curves) = self.curves_of_message(m) {
            return Some(Target::Curves(curves));
        }
        if m.code == pathcraft_engine::code::SELECT_OUTER_CURVES {
            return self.reselect_of_message(m).map(Target::Reselect);
        }
        let job = self.ws.job.as_ref();
        match m.location.as_ref()? {
            Location::Job { pointer, .. } => job_target(&job?.job, pointer, &m.scope),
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
            Location::Param { .. } | Location::Point { .. } | Location::Curves { .. } => None,
        }
    }

    /// Click-to-locate: shows what message `seq` points at (selects and opens its editor and
    /// focuses the field, shows its G-code line, centres the 3D view on its point, or opens
    /// the Verify tab). Returns whether anything was shown.
    pub fn locate_message(&mut self, seq: u64) -> bool {
        let Some(target) = self.message_target(seq) else {
            return false;
        };
        let note = self.msgs.find(seq).map(Message::cause).unwrap_or_default();
        match target {
            // The field's editor, in the inspector opened for it (M2b.9).
            Target::Field { editor, pointer } => {
                self.expand(crate::panels::Pane::Inspector);
                self.open_editor(&editor, &pointer, note)
            }
            Target::Machine => {
                self.expand(crate::panels::Pane::Inspector);
                self.select(Selection::Machine);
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
                self.show_tab(BottomTab::Gcode);
                true
            }
            Target::Point(p) => {
                // A finding of the setup's calculation at that point: located as the Verify
                // tab's *Locate* does, into playback (M2b.13).
                let finding = self
                    .verify_report()
                    .and_then(|r| r.findings.iter().position(|f| f.point == Some(p)));
                if let Some(i) = finding {
                    return self.locate(i);
                }
                if self.ws.job.is_some()
                    && self.setup.is_some()
                    && (self.view_stale || self.view_setup != self.setup)
                {
                    self.refresh_view();
                }
                self.view.look_at(p)
            }
            Target::Curves(curves) => {
                // The curves' numbers are those of the setup the message is about: its scene.
                let of = self.msgs.find(seq).map(|m| m.scope.clone());
                if let Some(Scope::Calc(s) | Scope::Export(s)) = of
                    && self.setup.as_deref() != Some(s.as_str())
                {
                    if !self.setups.contains(&s) {
                        return false;
                    }
                    self.select(Selection::Program(s));
                }
                self.show_curves(curves)
            }
            Target::Reselect(change) => self.ask_reselect(change),
            Target::Verify(s) => {
                if !self.setups.contains(&s) {
                    return false;
                }
                // The setup's program in the job tree, its findings in the Verify tab.
                self.select(Selection::Program(s));
                self.show_tab(BottomTab::Verify);
                true
            }
        }
    }

    /// Selects the node of `editor` in the job tree, so the inspector shows its editor, and
    /// asks the editor to focus the field at `pointer`, marked with `note`.
    fn open_editor(&mut self, editor: &str, pointer: &str, note: String) -> bool {
        let Some(j) = self.ws.job.as_ref() else {
            return false;
        };
        let (kind, id) = editor.split_once(':').unwrap_or((editor, ""));
        let node = match kind {
            "op" if j.find_op(id).is_some() => Selection::Op(id.to_owned()),
            // The editor of a new item is shown only while it is open.
            "new-op" if matches!(self.ws.selection, Selection::NewOp(_)) => {
                self.ws.selection.clone()
            }
            "setup" if j.setup_index(id).is_some() => Selection::Setup(id.to_owned()),
            // Or the placeholder row that shows it (M2b.18).
            "new-setup"
                if matches!(
                    self.ws.selection,
                    Selection::NewSetup | Selection::Todo(crate::job_tree::Todo::Setup)
                ) =>
            {
                self.ws.selection.clone()
            }
            "part" if j.position("parts", id).is_some() => Selection::Part(id.to_owned()),
            "tool" if j.position("tools", id).is_some() => Selection::Tool(id.to_owned()),
            // The job's inline machine, in the Machine node's inspector (M2n.1).
            "machine" if j.job["machine"].get("inline").is_some() => Selection::Machine,
            "new-tool" => Selection::NewTool,
            "laser" if j.position("lasers", id).is_some() => Selection::Laser(id.to_owned()),
            "new-laser" => Selection::NewLaser,
            _ => return false,
        };
        self.select(node);
        self.ws.focus = (!pointer.is_empty()).then(|| crate::workspace::Focus {
            editor: editor.to_owned(),
            pointer: pointer.to_owned(),
            note,
            reveal: false,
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
        let mut act = None;
        egui::ScrollArea::vertical()
            .id_salt("messages_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.msgs.current.is_empty() {
                    theme::hint(ui, NO_MESSAGES);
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
                    // The root cause first (M2b.11): an error with one problem listed under it
                    // shows that problem, the error folded into its details; with several, the
                    // error sums them up and each follows as its own message.
                    let mut rows = |ui: &mut Ui| {
                        for m in &tops {
                            let children: Vec<&Message> = current
                                .iter()
                                .filter(|c| c.part_of == Some(m.seq))
                                .collect();
                            let alone = Around::alone(m);
                            match children.as_slice() {
                                [] => self.message_card(ui, m, alone, &mut act),
                                [only] => {
                                    let around = Around {
                                        wrapped: Some(m),
                                        ..alone
                                    };
                                    self.message_card(ui, only, around, &mut act);
                                }
                                many => {
                                    let around = Around {
                                        first: many.first().copied(),
                                        ..alone
                                    };
                                    self.message_card(ui, m, around, &mut act);
                                    for child in many {
                                        ui.indent(("message_child", child.seq), |ui| {
                                            let around = Around::alone(child);
                                            self.message_card(ui, child, around, &mut act);
                                        });
                                    }
                                }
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
                                let around = Around {
                                    dim: true,
                                    ..Around::alone(m)
                                };
                                self.message_card(ui, m, around, &mut act);
                            }
                        });
                }
            });
        if clear {
            self.clear_messages();
        }
        match act {
            Some(Act::Locate(seq)) => {
                self.locate_message(seq);
            }
            Some(Act::Copy(text)) => ui.ctx().copy_text(text),
            None => {}
        }
    }

    /// One message as a card in its severity's colour and icon (M2b.11): the headline, the
    /// cause, one button with what to do beside it, and the folded details (code, command,
    /// where it points, the message as reported), with what is `around` it.
    fn message_card(&self, ui: &mut Ui, m: &Message, around: Around<'_>, act: &mut Option<Act>) {
        let Around {
            severity,
            wrapped,
            first,
            dim,
        } = around;
        let sev = theme_severity(severity);
        let (color, text) = if dim {
            (theme::color::HINT, theme::color::HINT)
        } else {
            (sev.color(), theme::color::TEXT)
        };
        // Where the message points, else where the summary it stands for or its first
        // problem does.
        let located = std::iter::once(m)
            .chain(wrapped)
            .chain(first)
            .find_map(|x| self.message_target(x.seq).map(|t| (x.seq, t)));
        theme::notice(ui, sev, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(m.headline()).strong().color(color));
                theme::hint(ui, format!("· {}", self.scope_label(&m.scope)));
            });
            ui.add(egui::Label::new(egui::RichText::new(m.cause()).color(text)).wrap());
            let details = card_details(m, wrapped);
            // Wrapped, so what to do stays readable in a narrow panel.
            ui.horizontal_wrapped(|ui| {
                let (label, icon, hint) = button_for(located.as_ref().map(|(_, t)| t));
                if ui
                    .add(ActionButton::new(label).icon(icon).small())
                    .on_hover_text(hint)
                    .clicked()
                {
                    *act = Some(match &located {
                        Some((seq, _)) => Act::Locate(*seq),
                        None => Act::Copy(details.join("\n")),
                    });
                }
                if let Some(a) = m.action() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("What to do: {a}"))
                                .color(theme::color::HINT),
                        )
                        .wrap(),
                    );
                }
            });
            egui::CollapsingHeader::new(DETAILS)
                .id_salt(("message_details", m.seq, dim))
                .default_open(false)
                .show(ui, |ui| {
                    for line in &details {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(line).small().color(theme::color::LABEL),
                            )
                            .wrap(),
                        );
                    }
                });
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
        egui::Area::new(egui::Id::unique("messages_toast"))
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
                            let cut = if t.text.chars().count() > 120 {
                                "…"
                            } else {
                                ""
                            };
                            ui.add(egui::Label::new(format!("{short}{cut}")).wrap());
                            match t.more {
                                0 => {}
                                1 => {
                                    theme::hint(ui, "and 1 more problem");
                                }
                                n => {
                                    theme::hint(ui, format!("and {n} more problems"));
                                }
                            }
                            show = ui
                                .add(ActionButton::new("Show messages").primary().small())
                                .clicked();
                        });
                    });
            });
        if show {
            self.show_tab(BottomTab::Messages);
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
                "headline": m.headline(),
                "cause": m.cause(),
                "locatable": self.message_target(m.seq).is_some(),
            })
        };
        let c = self.msgs.counts();
        json!({
            "counts": { "errors": c.errors, "warnings": c.warnings, "info": c.info },
            "current": self.msgs.current.iter().map(one).collect::<Vec<_>>(),
            "earlier": self.msgs.earlier.iter().map(one).collect::<Vec<_>>(),
            "earlier_trimmed": self.msgs.trimmed,
            "toast": self.msgs.toast.as_ref().map(|t| json!({
                "seq": t.seq, "title": t.title, "message": t.text, "more": t.more,
            })),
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

/// What a message card shows besides its message.
#[derive(Debug, Clone, Copy)]
struct Around<'a> {
    /// The card's colour: that of the error a root cause stands for.
    severity: Severity,
    /// The summary a root cause stands for, folded into its details.
    wrapped: Option<&'a Message>,
    /// The first problem of a summary with several, where its button goes when the summary
    /// points nowhere itself.
    first: Option<&'a Message>,
    /// An earlier message, in the hint colour.
    dim: bool,
}

impl Around<'_> {
    fn alone(m: &Message) -> Self {
        Around {
            severity: m.severity,
            wrapped: None,
            first: None,
            dim: false,
        }
    }
}

/// What a message card's button does when clicked.
enum Act {
    /// Shows what message `seq` points at ([`Shell::locate_message`]).
    Locate(u64),
    /// Copies the details to the clipboard.
    Copy(String),
}

/// The folded section of a message card.
pub const DETAILS: &str = "Details";
/// The labels of a message card's one button, by what the message points at.
pub const SHOW_FIELD: &str = "Show field";
pub const SHOW_MACHINE: &str = "Show machine";
pub const SHOW_LINE: &str = "Show G-code line";
pub const SHOW_PLACE: &str = "Show in 3D view";
pub const SHOW_FINDINGS: &str = "Show findings";
pub const COPY_DETAILS: &str = "Copy details";

/// The button of a message that points at `target`: its label, icon and tooltip. A message
/// that points at nothing the app can show copies its details, for a report.
pub fn button_for(target: Option<&Target>) -> (&'static str, Icon, &'static str) {
    match target {
        Some(Target::Field { .. }) => (
            SHOW_FIELD,
            Icon::Locate,
            "Open its editor at the field it is about",
        ),
        Some(Target::Machine) => (
            SHOW_MACHINE,
            Icon::Locate,
            "Show the machine in the job tree",
        ),
        Some(Target::Gcode { .. }) => (SHOW_LINE, Icon::Locate, "Show its line in the G-code tab"),
        Some(Target::Point(_)) => (SHOW_PLACE, Icon::Locate, "Centre the 3D view on its place"),
        Some(Target::Curves(_)) => (
            SHOW_PLACE,
            Icon::Locate,
            "Show the contours in the 3D view, with a mark at every place where they cross",
        ),
        Some(Target::Reselect(_)) => (
            crate::crossings::SELECT_OUTER,
            Icon::Operation,
            "Shows the change to the operation's geometry first; nothing changes until you \
             confirm it",
        ),
        Some(Target::Verify(_)) => (
            SHOW_FINDINGS,
            Icon::Locate,
            "Show the findings in the Verify tab",
        ),
        None => (
            COPY_DETAILS,
            Icon::Copy,
            "Copy the details (code, command, where, the message as reported), for a report",
        ),
    }
}

/// The details of message `m` folded under its card, with those of the summary it was
/// `wrapped` in when the card shows the root cause in that summary's place.
pub fn card_details(m: &Message, wrapped: Option<&Message>) -> Vec<String> {
    let mut lines = m.details();
    if let Some(w) = wrapped {
        lines.push("Reported with:".to_owned());
        lines.extend(w.details());
    }
    lines
}

#[cfg(test)]
mod tests;
