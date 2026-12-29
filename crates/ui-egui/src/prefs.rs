//! Preferences (M2c.4, architecture §9.1): a dialog, opened from the Job tab's
//! *Preferences…* or with *Ctrl+,* (not while typing), for how the shell behaves between jobs:
//!
//! * **Tooltips**: when they show, as egui's tooltip delay ([`Tooltips`]: at once, after a short
//!   delay, which is egui's own, or after a long one), and whether an editor's fields say what
//!   they are for in their tooltips ([`hints_shown`]; the hints are no lines under the fields
//!   since M2d.3; a field's error, its state note, the place its value came from and its value
//!   in the second unit always show under it).
//! * **New jobs**: the machine *New job* (and a part imported without a job) starts for, from
//!   the machine library; and the stock material a new setup's editor starts with, from the
//!   job format's materials (none: the editor asks). A job's machine is changed on its job
//!   tree's Machine node.
//! * **Display units** (M2c.5, [`crate::units`]): lengths shown and typed in millimetres (the
//!   default) or inches, feeds in mm/min or in/min, everywhere the shell shows one: the
//!   editors' fields and their units, defaults and notes, the status bar's boxes, the job
//!   tree, the placement notices, the 3D view's legend, the tool library. The job, the
//!   commands and the G-code stay in mm (a typed inch value is sent × 25.4, exactly), and the
//!   program's units (G20/G21) are the machine's. The units do not change while an editor has
//!   edits not applied (*Apply preferences* says so): its fields are shown and read in the
//!   units it was loaded in, and every editor loads again in the new units once they apply.
//! * **Folders**: where the file dialogs start. *Open…* starts in the jobs folder and *Import
//!   part…* in the parts folder when they are set; *Save as…* and *Export G-code…* start beside
//!   the job's file, else in the jobs folder. A folder that is not set leaves the dialogs where
//!   they started before: beside the open job or the newest recent file.
//!
//! * **Autosave** (M2i.10, [`crate::autosave`]): how often a job with unsaved edits is written
//!   aside for recovery after a crash, in minutes, or never.
//! * **G-code sender** (M2k.1, D148, [`crate::send`]): the command line *Send to machine*
//!   starts, with `{file}` where the program's file goes, under *Machines*. A line the sender
//!   cannot use is an error under the field, and the preferences are not applied with it.
//!
//! Nothing applies while the dialog is open: *Apply preferences* applies and stores what it
//! shows, *Cancel preferences* (or Escape, or a click beside the dialog) drops it.
//!
//! The preferences are kept in the settings store as [`PREFS_NAME`] ([`Prefs`]), beside the
//! panel layout and read the same way: a file that cannot be read, or a value that is not what
//! its key holds, is a start-up notice, and that value starts at its default (display units
//! that are neither `"mm"` nor `"inch"` are mm meanwhile, and the dialog says so under its
//! choice until one is applied); a store that
//! fails is a warning. A default machine that is not in the machine library is a start-up
//! notice, and a new job is for the library's first machine meanwhile.
//!
//! The dialog's controls run no command (`crate::actions::LOCAL`); *New job* then runs its
//! usual `job.new` with the default machine, and a new setup its usual `job.edit`.

use crate::Shell;
use crate::files::DialogRequest;
use crate::files::FileKind;
use crate::files::Picked;
use crate::icons::Icon;
use crate::messages::code;
use crate::theme;
use crate::theme::ActionButton;
use crate::units::Units;
use egui::Ui;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::path::Path;

pub mod groups;
pub mod new_job;
pub mod new_op;
use groups::Filter;
use groups::Group;
use groups::LibraryAction;
use new_job::OriginPref;
use new_op::OpDefaults;
use new_op::OpDraft;

/// The settings name of the preferences.
pub const PREFS_NAME: &str = "prefs.json";

/// The schema id of the preferences (`{"schema", "tooltips", "hints", "units", "new_job":
/// {"machine", "material", "origin", "fit_margin", "open_last"}, "new_operation": {…},
/// "folders": {"jobs", "parts"}, "autosave_minutes", "sender"}`, every key but the schema
/// optional; `sender`, M2k.1, is additive too (a file without it sets no G-code sender);
/// `units`, M2c.5, `new_operation`, M2i.11 ([`new_op`]), `autosave_minutes`, M2i.10, and
/// `new_job`'s `origin`, `fit_margin` and `open_last`, M2i.12 ([`new_job`]), are additive keys:
/// a file without them is in mm, sets none of those defaults and autosaves every
/// [`DEFAULT_AUTOSAVE_MINUTES`], and a shell that does not know them ignores them).
pub const PREFS_SCHEMA: &str = "pathcraft.prefs/1";

/// The largest preferences file read or written. Every value at its cap stays well below it
/// (two lists of library names of 64 names of 128 characters, two folder paths of 4096 bytes,
/// each escaped as JSON: under 100 KB); a larger file is not one this shell wrote, and a store
/// that would be larger is refused with a warning (M2i.9).
pub const MAX_PREFS_BYTES: usize = 128 * 1024;

/// The longest folder path kept, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;

/// The longest machine id or material name kept, in characters.
pub const MAX_NAME_CHARS: usize = 128;

/// How often a job with unsaved edits is written aside by default, in minutes (M2i.10).
pub const DEFAULT_AUTOSAVE_MINUTES: u32 = 5;
/// The longest autosave interval kept, in minutes.
pub const MAX_AUTOSAVE_MINUTES: u32 = 60;
/// The dialog's autosave choices, in minutes; 0 is off.
pub const AUTOSAVE_CHOICES: [u32; 7] = [0, 1, 2, 5, 10, 15, 30];

/// The ribbon's button (Job tab) and the key's action that open the dialog.
pub const PREFERENCES: &str = "Preferences…";
/// The dialog's buttons ([`crate::actions::LOCAL`]).
pub const APPLY: &str = "Apply preferences";
pub const CANCEL: &str = "Cancel preferences";
pub const CHOOSE_JOBS: &str = "Choose jobs folder…";
pub const CLEAR_JOBS: &str = "Clear jobs folder";
pub const CHOOSE_PARTS: &str = "Choose parts folder…";
pub const CLEAR_PARTS: &str = "Clear parts folder";
/// The dialog's choices and fields, by their accessibility labels.
pub const TOOLTIPS: &str = "Tooltips";
pub const HINTS: &str = "Hints in tooltips";
pub const MACHINE: &str = "Default machine";
pub const MATERIAL: &str = "Default material";
pub const MATERIAL_NAME: &str = "Default material name";
pub const UNITS: &str = "Display units";
pub const AUTOSAVE: &str = "Autosave interval";

/// The default machine's choice that sets none: the library's first machine.
pub const FIRST_MACHINE: &str = "The library's first machine";
/// The default material's choice that sets none: each new setup chooses its own.
pub const NO_MATERIAL: &str = "None: chosen in each setup";

/// When a tooltip shows: egui's tooltip delay (`Style::interaction::tooltip_delay`), after the
/// pointer rests on a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tooltips {
    /// As soon as the pointer rests.
    AtOnce,
    /// After half a second (egui's default).
    #[default]
    Short,
    /// After a second and a half.
    Long,
}

impl Tooltips {
    pub const ALL: [Tooltips; 3] = [Tooltips::AtOnce, Tooltips::Short, Tooltips::Long];

    /// Its value in [`PREFS_NAME`].
    pub fn key(self) -> &'static str {
        match self {
            Tooltips::AtOnce => "at_once",
            Tooltips::Short => "short",
            Tooltips::Long => "long",
        }
    }

    /// Its words in the dialog.
    pub fn text(self) -> &'static str {
        match self {
            Tooltips::AtOnce => "At once",
            Tooltips::Short => "After a short delay (0.5 s)",
            Tooltips::Long => "After a long delay (1.5 s)",
        }
    }

    /// The delay, in seconds.
    pub fn delay(self) -> f32 {
        match self {
            Tooltips::AtOnce => 0.0,
            Tooltips::Short => 0.5,
            Tooltips::Long => 1.5,
        }
    }

    fn of_key(key: &str) -> Option<Tooltips> {
        Tooltips::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// A stock material, as the job format writes it (`stock.material`): a kind for the plastic
/// and the wood (optional, M2h.2: none is any), a name for any other material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockMaterial {
    Aluminium,
    Plastic(Option<String>),
    Wood(Option<String>),
    Pcb,
    Other(String),
}

impl StockMaterial {
    /// The variants' values in the job format, in the order the dialog lists them.
    pub const KEYS: [&'static str; 5] = ["aluminium", "plastic", "wood", "pcb", "other"];

    /// The material as the job format writes it.
    pub fn to_value(&self) -> Value {
        match self {
            StockMaterial::Aluminium => json!("aluminium"),
            StockMaterial::Pcb => json!("pcb"),
            StockMaterial::Plastic(k) => json!({ "plastic": kind_object(k) }),
            StockMaterial::Wood(k) => json!({ "wood": kind_object(k) }),
            StockMaterial::Other(n) => json!({ "other": n }),
        }
    }

    /// The material written as the job format writes it; `None` for anything else (an
    /// unknown variant, a name that is empty or longer than [`MAX_NAME_CHARS`]).
    pub fn from_value(v: &Value) -> Option<StockMaterial> {
        let name = |v: &Value| {
            v.as_str()
                .filter(|s| valid_name(s))
                .map(|s| s.trim().to_owned())
        };
        match v {
            Value::String(s) => match s.as_str() {
                "aluminium" => Some(StockMaterial::Aluminium),
                "pcb" => Some(StockMaterial::Pcb),
                _ => None,
            },
            Value::Object(o) if o.len() == 1 => {
                let (k, inner) = o.iter().next()?;
                // No kind is any (M2h.2); a kind given must be a valid name.
                let kind = || match inner {
                    Value::Object(b) if b.is_empty() => Some(None),
                    Value::Object(b) if b.len() == 1 => b.get("kind").and_then(name).map(Some),
                    _ => None,
                };
                match k.as_str() {
                    "plastic" => kind().map(StockMaterial::Plastic),
                    "wood" => kind().map(StockMaterial::Wood),
                    "other" => name(inner).map(StockMaterial::Other),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The material from the dialog's choice (a value of [`StockMaterial::KEYS`]) and name.
    fn of_choice(key: &str, name: &str) -> Result<StockMaterial, String> {
        let named = |f: &dyn Fn(String) -> StockMaterial| {
            if valid_name(name) {
                Ok(f(name.trim().to_owned()))
            } else if name.trim().is_empty() {
                Err("Give the material's name".to_owned())
            } else {
                Err(format!(
                    "The material's name is longer than {MAX_NAME_CHARS} characters"
                ))
            }
        };
        // A plastic's or a wood's kind may be left empty: any (M2h.2).
        let kind = |f: fn(Option<String>) -> StockMaterial| {
            if name.trim().is_empty() {
                Ok(f(None))
            } else {
                named(&|n| f(Some(n)))
            }
        };
        match key {
            "aluminium" => Ok(StockMaterial::Aluminium),
            "pcb" => Ok(StockMaterial::Pcb),
            "plastic" => kind(StockMaterial::Plastic),
            "wood" => kind(StockMaterial::Wood),
            "other" => named(&StockMaterial::Other),
            _ => Err(format!("{key} is no material of the job format")),
        }
    }

    /// Its variant's value in the job format.
    pub fn key(&self) -> &'static str {
        match self {
            StockMaterial::Aluminium => "aluminium",
            StockMaterial::Plastic(_) => "plastic",
            StockMaterial::Wood(_) => "wood",
            StockMaterial::Pcb => "pcb",
            StockMaterial::Other(_) => "other",
        }
    }

    /// The plastic's or the wood's kind, or the other material's name.
    pub fn name(&self) -> Option<&str> {
        match self {
            StockMaterial::Plastic(n) | StockMaterial::Wood(n) => n.as_deref(),
            StockMaterial::Other(n) => Some(n),
            StockMaterial::Aluminium | StockMaterial::Pcb => None,
        }
    }
}

/// A material's kind in the job format: `{ "kind": … }`, or `{}` for none.
fn kind_object(kind: &Option<String>) -> Value {
    match kind {
        Some(k) => json!({ "kind": k }),
        None => json!({}),
    }
}

/// A machine id or a material's name: not blank, at most [`MAX_NAME_CHARS`] characters, no
/// control characters.
fn valid_name(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.chars().count() <= MAX_NAME_CHARS && !t.chars().any(char::is_control)
}

/// A folder as kept: absolute, at most [`MAX_PATH_BYTES`], no control characters.
fn valid_folder(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_PATH_BYTES
        && Path::new(s).is_absolute()
        && !s.chars().any(char::is_control)
}

/// A list of tool library names as the preferences keep them: at most as many as a job
/// lists, each a name a library can have, none twice.
fn library_names(x: &Value) -> Option<Vec<String>> {
    let list = x.as_array()?;
    if list.len() > pathcraft_engine::libraries::MAX_LIBRARY_FILES {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    for n in list {
        let n = n.as_str().filter(|n| valid_name(n))?.trim().to_owned();
        if names.contains(&n) {
            return None;
        }
        names.push(n);
    }
    Some(names)
}

/// The preferences, as [`PREFS_NAME`] keeps them.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    pub tooltips: Tooltips,
    /// An editor's fields say what they are for in their tooltips (their hints, M2d.3).
    pub hints: bool,
    /// The units lengths are shown and typed in (M2c.5).
    pub units: Units,
    /// The machine of a new job (`None`: the library's first).
    pub machine: Option<String>,
    /// The stock material a new setup's editor starts with (`None`: chosen in each setup).
    pub material: Option<StockMaterial>,
    /// Where *Open…* (and *Save as…* of a job without a file) starts, absolute.
    pub jobs_folder: Option<String>,
    /// Where *Import part…* starts, absolute.
    pub parts_folder: Option<String>,
    /// How often a job with unsaved edits is written aside, in minutes; 0: never (M2i.10).
    pub autosave_minutes: u32,
    /// What a new operation's editor starts with (M2i.11).
    pub new_op: OpDefaults,
    /// The order the app lists the tool libraries in, by name (M2i.9; the others after them).
    pub library_order: Vec<String>,
    /// The tool libraries a new job uses, by name (M2i.9; its `libraries`, never its tools).
    pub libraries: Vec<String>,
    /// The coordinate origin a new setup's editor starts with (M2i.12; `None`: asked).
    pub origin: Option<OriginPref>,
    /// The margin *Fit to part* starts with, mm (M2i.12; `None`: 0).
    pub fit_margin: Option<f64>,
    /// Whether the last job opens at start (M2i.12).
    pub open_last: bool,
    /// The G-code sender's command line, with `{file}` (M2k.1, [`crate::send`]); `None`: none.
    pub sender: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            tooltips: Tooltips::default(),
            hints: true,
            units: Units::Mm,
            machine: None,
            material: None,
            jobs_folder: None,
            parts_folder: None,
            autosave_minutes: DEFAULT_AUTOSAVE_MINUTES,
            new_op: OpDefaults::default(),
            library_order: Vec::new(),
            libraries: Vec::new(),
            origin: None,
            fit_margin: None,
            open_last: false,
            sender: None,
        }
    }
}

impl Prefs {
    /// The preferences as they are stored; a value at its default is left out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = json!({
            "schema": PREFS_SCHEMA,
            "tooltips": self.tooltips.key(),
            "hints": self.hints,
        });
        if self.units != Units::Mm {
            v["units"] = json!(self.units.key());
        }
        let mut new_job = serde_json::Map::new();
        if let Some(m) = &self.machine {
            new_job.insert("machine".into(), json!(m));
        }
        if let Some(m) = &self.material {
            new_job.insert("material".into(), m.to_value());
        }
        if !self.libraries.is_empty() {
            new_job.insert("libraries".into(), json!(self.libraries));
        }
        if let Some(o) = self.origin {
            new_job.insert("origin".into(), o.to_value());
        }
        if let Some(m) = self.fit_margin {
            new_job.insert("fit_margin".into(), json!(m));
        }
        if self.open_last {
            new_job.insert("open_last".into(), json!(true));
        }
        if !new_job.is_empty() {
            v["new_job"] = Value::Object(new_job);
        }
        if !self.new_op.is_empty() {
            v["new_operation"] = self.new_op.to_value();
        }
        let mut folders = serde_json::Map::new();
        if let Some(f) = &self.jobs_folder {
            folders.insert("jobs".into(), json!(f));
        }
        if let Some(f) = &self.parts_folder {
            folders.insert("parts".into(), json!(f));
        }
        if !folders.is_empty() {
            v["folders"] = Value::Object(folders);
        }
        if self.autosave_minutes != DEFAULT_AUTOSAVE_MINUTES {
            v["autosave_minutes"] = json!(self.autosave_minutes);
        }
        if !self.library_order.is_empty() {
            v["tool_libraries"] = json!({ "order": self.library_order });
        }
        if let Some(s) = &self.sender {
            v["sender"] = json!(s);
        }
        let mut s = serde_json::to_string_pretty(&v).unwrap_or_default();
        s.push('\n');
        s.into_bytes()
    }

    /// Reads stored preferences. Whatever is wrong with them is a problem to report, never a
    /// panic: a file that is not such a file gives the defaults; a value that is not what its
    /// key holds is left at its default. A value that is not there is the default, without a
    /// problem (no `units`: mm); other keys are ignored (a later version's).
    pub fn parse(bytes: &[u8]) -> (Prefs, Vec<String>) {
        const DEFAULTS: &str = "every preference starts at its default";
        let mut prefs = Prefs::default();
        let mut problems = Vec::new();
        if bytes.len() > MAX_PREFS_BYTES {
            problems.push(format!(
                "the preferences ({PREFS_NAME}) are larger than {MAX_PREFS_BYTES} bytes; \
                 {DEFAULTS}"
            ));
            return (prefs, problems);
        }
        let v: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!(
                    "the preferences ({PREFS_NAME}) are not valid JSON ({e}); {DEFAULTS}"
                ));
                return (prefs, problems);
            }
        };
        if v["schema"] != PREFS_SCHEMA {
            problems.push(format!(
                "the preferences ({PREFS_NAME}) are not a {PREFS_SCHEMA} file; {DEFAULTS}"
            ));
            return (prefs, problems);
        }
        let mut bad = |what: &str, x: &Value, holds: &str, default: &str| {
            problems.push(format!(
                "the preferences' {what} is {}, not {holds}; {default}",
                shown(x)
            ));
        };
        match v.get("tooltips") {
            None => {}
            Some(x) => match x.as_str().and_then(Tooltips::of_key) {
                Some(t) => prefs.tooltips = t,
                None => bad(
                    "`tooltips`",
                    x,
                    "\"at_once\", \"short\" or \"long\"",
                    "tooltips show after a short delay",
                ),
            },
        }
        match v.get("hints") {
            None => {}
            Some(Value::Bool(b)) => prefs.hints = *b,
            Some(x) => bad("`hints`", x, "true or false", "the fields' hints show"),
        }
        match v.get("units") {
            None => {}
            Some(x) => match x.as_str().and_then(Units::of_key) {
                Some(u) => prefs.units = u,
                None => bad(
                    "display units value (`units`)",
                    x,
                    "\"mm\" or \"inch\"",
                    "lengths show in mm until other units are applied",
                ),
            },
        }
        let section = |key: &str, problems: &mut Vec<String>| match v.get(key) {
            None => None,
            Some(Value::Object(o)) => Some(o.clone()),
            Some(x) => {
                problems.push(format!(
                    "the preferences' `{key}` is {}, not an object; its preferences start at \
                     their defaults",
                    shown(x)
                ));
                None
            }
        };
        if let Some(o) = section("tool_libraries", &mut problems)
            && let Some(x) = o.get("order")
        {
            match library_names(x) {
                Some(names) => prefs.library_order = names,
                None => problems.push(format!(
                    "the preferences' order of the tool libraries is {}, not a list of library \
                     names; they are listed by file",
                    shown(x)
                )),
            }
        }
        if let Some(new_job) = section("new_job", &mut problems) {
            if let Some(x) = new_job.get("libraries") {
                match library_names(x) {
                    Some(names) => prefs.libraries = names,
                    None => problems.push(format!(
                        "the preferences' default tool libraries of a new job are {}, not a \
                         list of library names; a new job uses none",
                        shown(x)
                    )),
                }
            }
            if let Some(x) = new_job.get("machine") {
                match x.as_str().filter(|s| valid_name(s)) {
                    Some(m) => prefs.machine = Some(m.trim().to_owned()),
                    None => problems.push(format!(
                        "the preferences' default machine is {}, not a machine id of at most \
                         {MAX_NAME_CHARS} characters; a new job is for the library's first \
                         machine",
                        shown(x)
                    )),
                }
            }
            if let Some(x) = new_job.get("material") {
                match StockMaterial::from_value(x) {
                    Some(m) => prefs.material = Some(m),
                    None => problems.push(format!(
                        "the preferences' default material is {}, not a stock material of the \
                         job format; a new setup asks for its material",
                        shown(x)
                    )),
                }
            }
            if let Some(x) = new_job.get("origin") {
                match OriginPref::from_value(x) {
                    Some(o) => prefs.origin = Some(o),
                    None => problems.push(format!(
                        "the preferences' default origin is {}, not a stock corner or the stock \
                         top centre as the job format writes them; a new setup asks for its \
                         origin",
                        shown(x)
                    )),
                }
            }
            if let Some(x) = new_job.get("fit_margin") {
                match x.as_f64().filter(|m| new_job::margin_ok(*m)) {
                    Some(m) => prefs.fit_margin = Some(m),
                    None => problems.push(format!(
                        "the preferences' default Fit margin is {}, not a length of at least 0 \
                         mm and at most {} mm; Fit to part starts with 0",
                        shown(x),
                        new_job::MAX_MARGIN_MM
                    )),
                }
            }
            match new_job.get("open_last") {
                None => {}
                Some(Value::Bool(b)) => prefs.open_last = *b,
                Some(x) => problems.push(format!(
                    "the preferences' `open_last` is {}, not true or false; the last job does \
                     not open at start",
                    shown(x)
                )),
            }
        }
        if let Some(o) = section("new_operation", &mut problems) {
            prefs.new_op = OpDefaults::parse(&o, &mut problems);
        }
        if let Some(folders) = section("folders", &mut problems) {
            for (key, slot) in [
                ("jobs", &mut prefs.jobs_folder),
                ("parts", &mut prefs.parts_folder),
            ] {
                let Some(x) = folders.get(key) else {
                    continue;
                };
                match x.as_str().filter(|s| valid_folder(s)) {
                    Some(f) => *slot = Some(f.to_owned()),
                    None => problems.push(format!(
                        "the preferences' {key} folder is {}, not an absolute path of at most \
                         {MAX_PATH_BYTES} bytes; the file dialogs start where they did before",
                        shown(x)
                    )),
                }
            }
        }
        match v.get("autosave_minutes") {
            None => {}
            Some(x) => match x
                .as_u64()
                .and_then(|m| u32::try_from(m).ok())
                .filter(|m| *m <= MAX_AUTOSAVE_MINUTES)
            {
                Some(m) => prefs.autosave_minutes = m,
                None => problems.push(format!(
                    "the preferences' autosave interval (`autosave_minutes`) is {}, not a whole \
                     number of minutes from 0 (off) to {MAX_AUTOSAVE_MINUTES}; a job with \
                     unsaved edits is written aside every {DEFAULT_AUTOSAVE_MINUTES} minutes",
                    shown(x)
                )),
            },
        }
        if let Some(x) = v.get("sender") {
            match x
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(|s| (s, crate::send::check(s)))
            {
                Some((s, Ok(()))) => prefs.sender = Some(s.to_owned()),
                Some((_, Err(e))) => problems.push(format!(
                    "the preferences' G-code sender (`sender`) cannot be used ({e}); Send to \
                     machine starts no sender until one is set"
                )),
                None => problems.push(format!(
                    "the preferences' G-code sender (`sender`) is {}, not a command line; Send \
                     to machine starts no sender until one is set",
                    shown(x)
                )),
            }
        }
        (prefs, problems)
    }
}

/// The words of an autosave interval in the dialog.
pub fn autosave_text(minutes: u32) -> String {
    match minutes {
        0 => "Off".to_owned(),
        1 => "Every minute".to_owned(),
        m => format!("Every {m} minutes"),
    }
}

/// A value of the file as a problem names it, at most 80 characters of it.
fn shown(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 {
        let cut: String = s.chars().take(80).collect();
        format!("{cut}…")
    } else {
        s
    }
}

/// Where the shell keeps whether the fields' hints show, for the forms (in the context's
/// temporary data, written every frame).
fn hints_id() -> egui::Id {
    egui::Id::unique("pathcraft_prefs_hints_hidden")
}

/// Whether an editor's fields say what they are for (their hints) in their tooltips and
/// accessibility descriptions (the preference; true without one).
pub fn hints_shown(ctx: &egui::Context) -> bool {
    !ctx.data(|d| d.get_temp::<bool>(hints_id()).unwrap_or(false))
}

/// What the dialog shows while it is open: the preferences as they will be applied.
#[derive(Debug, Clone, PartialEq)]
struct Draft {
    tooltips: Tooltips,
    hints: bool,
    units: Units,
    /// Empty: the library's first.
    machine: String,
    /// A value of [`StockMaterial::KEYS`], or empty for none.
    material: String,
    /// The plastic's, the wood's or the other material's name.
    material_name: String,
    jobs_folder: Option<String>,
    parts_folder: Option<String>,
    autosave_minutes: u32,
    /// The defaults of new operations, lengths in `units`.
    op: OpDraft,
    /// An [`OriginPref::key`], or empty for none.
    origin: String,
    /// The Fit margin as typed, in `units`.
    fit_margin: String,
    open_last: bool,
    /// Why the last folder choice was not taken.
    error: Option<String>,
    /// The group shown (M2i.9).
    group: Group,
    /// The search.
    search: String,
    /// The libraries in the order shown, by name.
    lib_order: Vec<String>,
    /// Their order without a preference (by file): an order that is this one is not stored.
    file_order: Vec<String>,
    /// The names of the stored order that are no library here (a file that did not load):
    /// kept, after the others, when the preferences are written back.
    stale_order: Vec<String>,
    /// The libraries a new job uses, by name.
    new_job_libraries: Vec<String>,
    /// The name typed for *Add library*.
    new_library: String,
    /// The library whose removal waits for its confirmation.
    confirm_remove: Option<String>,
    /// The G-code sender's command line as typed; blank: none.
    sender: String,
}

impl Draft {
    fn of(p: &Prefs) -> Draft {
        Draft {
            tooltips: p.tooltips,
            hints: p.hints,
            units: p.units,
            machine: p.machine.clone().unwrap_or_default(),
            material: p
                .material
                .as_ref()
                .map(|m| m.key())
                .unwrap_or("")
                .to_owned(),
            material_name: p
                .material
                .as_ref()
                .and_then(|m| m.name())
                .unwrap_or_default()
                .to_owned(),
            jobs_folder: p.jobs_folder.clone(),
            parts_folder: p.parts_folder.clone(),
            autosave_minutes: p.autosave_minutes,
            op: OpDraft::of(&p.new_op, p.units),
            origin: p.origin.map(OriginPref::key).unwrap_or_default(),
            fit_margin: p.fit_margin.map(|m| p.units.num(m)).unwrap_or_default(),
            open_last: p.open_last,
            error: None,
            group: Group::default(),
            search: String::new(),
            lib_order: p.library_order.clone(),
            file_order: Vec::new(),
            stale_order: Vec::new(),
            new_job_libraries: p.libraries.clone(),
            new_library: String::new(),
            confirm_remove: None,
            sender: p.sender.clone().unwrap_or_default(),
        }
    }

    /// The G-code sender typed: none when blank, else a line the sender can use; the error is
    /// the preference's (M2k.1).
    fn sender(&self) -> Result<Option<String>, String> {
        if self.sender.trim().is_empty() {
            return Ok(None);
        }
        crate::send::check(&self.sender)
            .map(|()| Some(self.sender.clone()))
            .map_err(|e| format!("{}: {e}", crate::send::SENDER))
    }

    /// The preferences it shows, or why they cannot be applied.
    fn prefs(&self) -> Result<Prefs, String> {
        let material = match self.material.as_str() {
            "" => None,
            key => Some(StockMaterial::of_choice(key, &self.material_name)?),
        };
        let machine = match self.machine.trim() {
            "" => None,
            m if valid_name(m) => Some(m.to_owned()),
            _ => return Err("The machine id is not one the library can have".to_owned()),
        };
        Ok(Prefs {
            tooltips: self.tooltips,
            hints: self.hints,
            units: self.units,
            machine,
            material,
            jobs_folder: self.jobs_folder.clone(),
            parts_folder: self.parts_folder.clone(),
            autosave_minutes: self.autosave_minutes,
            new_op: self.op.read(self.units)?,
            // An order that is the files' needs no preference; names of libraries that are not
            // here now are kept after the others.
            library_order: if self.lib_order == self.file_order && self.stale_order.is_empty() {
                Vec::new()
            } else {
                self.lib_order
                    .iter()
                    .chain(&self.stale_order)
                    .cloned()
                    .collect()
            },
            // As they are kept, a library ticked now after them; the names of libraries that
            // are not here now among them (the dialog shows no box to untick them).
            libraries: self.new_job_libraries.clone(),
            origin: OriginPref::of_key(&self.origin),
            fit_margin: new_job::read_margin(&self.fit_margin, self.units)?,
            open_last: self.open_last,
            sender: self.sender()?,
        })
    }
}

/// What the shell keeps of the preferences.
#[derive(Debug, Default)]
pub(crate) struct PrefsState {
    pub prefs: Prefs,
    /// The preferences as the settings store last took (or gave) them, so they are written
    /// only when they changed.
    stored: Option<Prefs>,
    /// The dialog, while it is open.
    draft: Option<Draft>,
    /// Why the stored display units were not taken (an unknown value), shown under the
    /// dialog's choice until units are applied.
    pub units_problem: Option<String>,
    /// The rows the dialog drew last frame, by label (M2i.9, for the tests).
    pub drawn: Vec<&'static str>,
    /// The last job is still to open at start (M2i.12): the preferences asked for it, and it
    /// waits for the recovery offers ([`Shell::open_last_job`]).
    pub open_last_pending: bool,
}

/// Which folder of the preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Folder {
    Jobs,
    Parts,
}

/// What the dialog's user did this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Apply,
    Cancel,
    Choose(Folder),
    Library(LibraryAction),
}

impl Shell {
    /// The preferences in force.
    pub fn prefs(&self) -> &Prefs {
        &self.prefs.prefs
    }

    /// Whether the Preferences dialog is open.
    pub fn prefs_open(&self) -> bool {
        self.prefs.draft.is_some()
    }

    /// *Preferences…* (the Job tab's button, Ctrl+,): the dialog, showing the preferences in
    /// force.
    pub(crate) fn open_prefs(&mut self) {
        if self.prefs.draft.is_none() {
            let mut d = Draft::of(&self.prefs.prefs);
            d.lib_order = self
                .ordered_libraries()
                .iter()
                .map(|l| l.name.clone())
                .collect();
            d.file_order = self.libraries().iter().map(|l| l.name.clone()).collect();
            d.stale_order = self
                .prefs
                .prefs
                .library_order
                .iter()
                .filter(|n| self.library(n).is_none())
                .cloned()
                .collect();
            self.prefs.draft = Some(d);
        }
        self.repaint = true;
    }

    /// The dialog, opened at `group` (*Send to machine* without a sender, M2k.1).
    pub(crate) fn open_prefs_at(&mut self, group: Group) {
        self.open_prefs();
        if let Some(d) = self.prefs.draft.as_mut() {
            d.group = group;
            d.search.clear();
        }
    }

    /// The machine a new job is for under the preferences: the default machine while the
    /// library has it, else the library's first (none while the library is empty).
    fn default_machine(&self) -> String {
        let ids = self.machine_ids();
        match &self.prefs.prefs.machine {
            Some(m) if ids.contains(m) => m.clone(),
            _ => ids.into_iter().next().unwrap_or_default(),
        }
    }

    fn machine_ids(&self) -> Vec<String> {
        self.ws
            .machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect()
    }

    /// The stock material a new setup's editor starts with, as the job format writes it.
    pub(crate) fn default_material(&self) -> Option<Value> {
        self.prefs
            .prefs
            .material
            .as_ref()
            .map(StockMaterial::to_value)
    }

    /// The folder a dialog for `kind` starts in by the preferences, if one is set: the jobs
    /// folder for job files (and G-code), the parts folder for parts.
    pub(crate) fn pref_folder(&self, kind: FileKind) -> Option<String> {
        match kind {
            FileKind::Job => self.prefs.prefs.jobs_folder.clone(),
            FileKind::Part => self.prefs.prefs.parts_folder.clone(),
        }
    }

    /// Reads the preferences (first frame, after the machine library); a problem with them is
    /// a start-up notice, and they start as much as could be read. A new job is for the
    /// default machine from then on.
    pub(crate) fn load_prefs(&mut self) {
        if let Some(s) = &self.files.settings {
            match s.load(PREFS_NAME) {
                Ok(None) => {}
                Ok(Some(bytes)) => {
                    let (prefs, problems) = Prefs::parse(&bytes);
                    self.prefs.units_problem = problems
                        .iter()
                        .find(|p| p.contains("display units"))
                        .map(|p| {
                            let p = p.strip_prefix("the preferences' ").unwrap_or(p);
                            format!("The stored {p}")
                        });
                    // Stored units that were not taken are written over by the next apply,
                    // whatever it applies.
                    self.prefs.stored = match self.prefs.units_problem {
                        Some(_) => None,
                        None => Some(prefs.clone()),
                    };
                    self.prefs.prefs = prefs;
                    for p in problems {
                        self.notice(p);
                    }
                }
                Err(e) => self.notice(format!(
                    "the preferences ({PREFS_NAME}) cannot be read ({e}); every preference \
                     starts at its default"
                )),
            }
        }
        if let Some(m) = self.prefs.prefs.machine.clone()
            && !self.ws.machines.is_empty()
            && !self.machine_ids().contains(&m)
        {
            let first = self.default_machine();
            self.notice(format!(
                "the default machine of the preferences, {m}, is not in the machine library; a \
                 new job is for {first} until another default is chosen"
            ));
        }
        self.ws.new_machine = self.default_machine();
    }

    /// Writes the preferences when they changed; a failure is a warning (they stay in force
    /// until PathCraft closes).
    fn store_prefs(&mut self) {
        let prefs = self.prefs.prefs.clone();
        if self.prefs.stored.as_ref() == Some(&prefs) {
            return;
        }
        let Some(s) = self.files.settings.as_mut() else {
            return;
        };
        self.prefs.stored = Some(prefs.clone());
        let bytes = prefs.to_bytes();
        // Never a file the next start would refuse whole.
        let stored = if bytes.len() > MAX_PREFS_BYTES {
            Err(format!(
                "they would take {} bytes, more than the {MAX_PREFS_BYTES} a start reads",
                bytes.len()
            ))
        } else {
            s.store(PREFS_NAME, &bytes)
        };
        if let Err(e) = stored {
            self.msgs.push(
                Severity::Warning,
                code::PREFS_NOT_SAVED,
                format!("the preferences cannot be saved: {e}"),
                None,
                None,
            );
        }
    }

    /// The units lengths are shown and typed in (M2c.5).
    pub fn units(&self) -> Units {
        self.prefs.prefs.units
    }

    /// Why the display units cannot change to `units` now: an editor has edits not applied,
    /// which are shown in the units it was loaded in (M2c.5).
    fn units_blocked(&self, units: Units) -> Option<String> {
        if units == self.prefs.prefs.units {
            return None;
        }
        self.ws
            .forms
            .values()
            .any(crate::form::Form::changed)
            .then(|| {
                "An editor has edits not applied: apply or cancel them before the display units \
             change"
                    .to_owned()
            })
    }

    /// Every frame, before anything is drawn: the tooltip delay, whether hints show and the
    /// display units, as the preferences say.
    pub(crate) fn apply_prefs(&self, ctx: &egui::Context) {
        crate::units::set(ctx, self.prefs.prefs.units);
        let delay = self.prefs.prefs.tooltips.delay();
        if ctx.global_style().interaction.tooltip_delay != delay {
            ctx.all_styles_mut(|s| s.interaction.tooltip_delay = delay);
        }
        let hidden = !self.prefs.prefs.hints;
        ctx.data_mut(|d| d.insert_temp(hints_id(), hidden));
        new_job::set_margin(ctx, self.prefs.prefs.fit_margin);
    }

    /// The coordinate origin a new setup starts with, as the job format writes it (M2i.12).
    pub(crate) fn default_origin(&self) -> Option<Value> {
        self.prefs.prefs.origin.map(OriginPref::to_value)
    }

    /// The last job at start (M2i.12), every frame until it is settled: once no recovery
    /// offer is open (M2i.10), the newest recent job opens through the usual `job.open` when
    /// the preferences asked for it at start and no job is open. A recovered job is open, so
    /// nothing opens after *Recover*; after *Discard* or *Later* the last job does. Files named
    /// on the command line (held as a drop is until the offers are answered) go first: with
    /// any, nothing opens here.
    pub(crate) fn open_last_job(&mut self) {
        if !self.prefs.open_last_pending || self.recovery_offer().is_some() {
            return;
        }
        self.prefs.open_last_pending = false;
        if self.ws.job.is_some() || !self.dropped.is_empty() {
            return;
        }
        let Some(path) = self
            .files
            .recent
            .newest(FileKind::Job)
            .map(|e| e.path.clone())
        else {
            return;
        };
        self.open_job_file(&path);
    }

    /// Applies what the dialog shows: the preferences in force and stored, and a new job for
    /// the default machine when that changed.
    fn apply_draft(&mut self, prefs: Prefs) {
        let machine_changed = prefs.machine != self.prefs.prefs.machine;
        // Applied units are the user's choice: the stored value's problem is gone.
        self.prefs.units_problem = None;
        self.prefs.prefs = prefs;
        self.prefs.draft = None;
        if machine_changed {
            self.ws.new_machine = self.default_machine();
        }
        self.store_prefs();
    }

    /// The folder dialog for one of the folders: it starts in that folder, else where the
    /// file dialogs of its kind start.
    fn choose_folder(&mut self, which: Folder) {
        let (kind, title) = match which {
            Folder::Jobs => (FileKind::Job, "Choose the jobs folder"),
            Folder::Parts => (FileKind::Part, "Choose the parts folder"),
        };
        let current = self.prefs.draft.as_ref().and_then(|d| match which {
            Folder::Jobs => d.jobs_folder.clone(),
            Folder::Parts => d.parts_folder.clone(),
        });
        let request = DialogRequest {
            title,
            filters: &[],
            directory: current.or_else(|| self.start_dir(kind)),
            file_name: None,
        };
        let picked = match self.files.dialog.as_mut() {
            Some(d) => d.folder(&request),
            None => Picked::Failed("no file dialog is available here".to_owned()),
        };
        let Some(draft) = self.prefs.draft.as_mut() else {
            return;
        };
        draft.error = None;
        match picked {
            Picked::Path(p) if valid_folder(&p) => match which {
                Folder::Jobs => draft.jobs_folder = Some(p),
                Folder::Parts => draft.parts_folder = Some(p),
            },
            Picked::Path(p) => {
                draft.error = Some(format!(
                    "{p}: the folder dialog returned a path that is not absolute (or too long); \
                     the folder is as it was"
                ));
            }
            Picked::Cancelled => {}
            Picked::Failed(e) => {
                draft.error = Some(format!("The folder dialog failed: {e}"));
            }
        }
    }

    /// The Preferences dialog, while it is open (a modal: nothing behind it takes clicks or
    /// keys): the search, the groups and the chosen group's rows (M2i.9, [`groups`]).
    pub(crate) fn prefs_ui(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.prefs.draft.clone() else {
            return;
        };
        let machines = self.ws.machines.clone();
        let dialog = self.dialog_ready();
        let kept = self.files.settings.is_some();
        let config = self.files.settings.as_ref().and_then(|s| s.folder());
        let libraries: Vec<groups::LibraryRow> = self
            .libraries()
            .iter()
            .map(|l| groups::LibraryRow {
                name: l.name.clone(),
                tools: l.tools.len(),
                file: l.file.clone(),
            })
            .collect();
        let units_problem = self.prefs.units_problem.clone();
        let blocked = self.units_blocked(draft.units);
        let mut answer = None;
        let mut drawn = Vec::new();
        let width = 760.0f32.min(ctx.content_rect().width() - 64.0).max(320.0);
        // One height for every group, so the dialog keeps its size and place as groups change.
        let height = (ctx.content_rect().height() - 260.0).clamp(160.0, 520.0);
        let modal = egui::Modal::new(egui::Id::unique("prefs_dialog"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                // What the dialog is for, in the heading's tooltip (M2d.3).
                theme::heading(ui, "Preferences").on_hover_text(
                    "How PathCraft behaves between jobs. Nothing changes in the open job; Apply \
                     preferences applies them.",
                );
                ui.add_space(theme::space::S);
                theme::text_edit(
                    ui,
                    &mut draft.search,
                    groups::SEARCH,
                    "Search preferences",
                    width,
                );
                ui.add_space(theme::space::S);
                let shown = groups::groups_matching(&draft.search);
                if !shown.contains(&draft.group)
                    && let Some(g) = shown.first()
                {
                    draft.group = *g;
                }
                if shown.is_empty() {
                    ui.allocate_ui(egui::vec2(width, height), |ui| {
                        ui.set_min_size(egui::vec2(width, height));
                        ui.weak(groups::NO_MATCH);
                    });
                } else {
                    ui.horizontal_top(|ui| {
                        groups::group_list(ui, &shown, &mut draft.group);
                        // A separator of the group area's height: one that spans what is
                        // available would grow the modal every frame.
                        ui.add_sized([8.0, height], egui::Separator::default().vertical());
                        ui.vertical(|ui| {
                            ui.set_min_height(height);
                            egui::ScrollArea::vertical()
                                .id_salt("prefs_group")
                                .min_scrolled_height(height)
                                .max_height(height)
                                .show(ui, |ui| {
                                    let search = draft.search.clone();
                                    let mut f = Filter::new(&search, &mut drawn);
                                    let group = draft.group;
                                    groups::heading(ui, group);
                                    match group {
                                        Group::General => general_rows(ui, &mut f, &mut draft),
                                        Group::Appearance => {
                                            appearance_rows(ui, &mut f, &mut draft)
                                        }
                                        Group::Units => {
                                            let before = draft.units;
                                            units_rows(
                                                ui,
                                                &mut f,
                                                &mut draft,
                                                units_problem.as_deref(),
                                            );
                                            if draft.units != before {
                                                draft.op.convert(before, draft.units);
                                                if let Ok(Some(m)) =
                                                    new_job::read_margin(&draft.fit_margin, before)
                                                {
                                                    draft.fit_margin = draft.units.num(m);
                                                }
                                            }
                                        }
                                        Group::NewJobs => {
                                            new_job_rows(ui, &mut f, &mut draft);
                                            new_op_rows(ui, &mut f, &mut draft);
                                        }
                                        Group::ToolLibraries => {
                                            if let Some(a) = groups::libraries_ui(
                                                ui,
                                                &mut f,
                                                &mut draft,
                                                &libraries,
                                                config.as_deref(),
                                            ) {
                                                answer = Some(Answer::Library(a));
                                            }
                                        }
                                        Group::Machines => {
                                            machine_rows(ui, &mut f, &mut draft, &machines)
                                        }
                                        Group::Files => {
                                            if let Some(a) = folder_rows(
                                                ui,
                                                &mut f,
                                                &mut draft,
                                                dialog,
                                                config.as_deref(),
                                            ) {
                                                answer = Some(a);
                                            }
                                        }
                                        Group::About => groups::about_rows(ui, &mut f),
                                    }
                                });
                        });
                    });
                }
                if let Some(e) = &draft.error {
                    theme::status(ui, theme::Severity::Error, e);
                }
                if !kept {
                    theme::status(
                        ui,
                        theme::Severity::Warning,
                        "No settings store here: the preferences apply until PathCraft closes",
                    );
                }
                ui.add_space(theme::space::M);
                let ready = match &blocked {
                    Some(why) => Err(why.clone()),
                    None => draft.prefs(),
                };
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(
                        ready.is_ok(),
                        ActionButton::new(APPLY).icon(Icon::Verified).primary(),
                    );
                    let r = match &ready {
                        Ok(_) => r.on_hover_text(
                            "Applies these preferences and keeps them in the settings (runs no \
                             command)",
                        ),
                        Err(why) => r.on_disabled_hover_text(why),
                    };
                    if r.clicked() {
                        answer = Some(Answer::Apply);
                    }
                    if theme::button(ui, CANCEL)
                        .on_hover_text("Closes the dialog; the preferences stay as they were")
                        .clicked()
                    {
                        answer = Some(Answer::Cancel);
                    }
                });
                if let Err(why) = &ready {
                    theme::status(ui, theme::Severity::Warning, why);
                }
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(Answer::Cancel);
        }
        self.prefs.drawn = drawn;
        self.prefs.draft = Some(draft.clone());
        match answer {
            None => {}
            Some(Answer::Cancel) => {
                self.prefs.draft = None;
                self.repaint = true;
            }
            Some(Answer::Apply) => {
                if let (Ok(p), None) = (draft.prefs(), &blocked) {
                    self.apply_draft(p);
                }
                self.repaint = true;
            }
            Some(Answer::Choose(which)) => {
                self.choose_folder(which);
                self.repaint = true;
            }
            Some(Answer::Library(a)) => {
                self.library_action(a);
                self.repaint = true;
            }
        }
    }

    /// What the *Tool libraries* group asked: a library added or removed at once (the
    /// dialog's order follows), a folder shown in the file manager.
    fn library_action(&mut self, a: LibraryAction) {
        match a {
            LibraryAction::Add(name) => {
                if self.add_library(&name)
                    && let Some(d) = self.prefs.draft.as_mut()
                    && !d.lib_order.contains(&name)
                {
                    d.lib_order.push(name);
                }
                let files: Vec<String> = self.libraries().iter().map(|l| l.name.clone()).collect();
                if let Some(d) = self.prefs.draft.as_mut() {
                    d.file_order = files;
                }
            }
            LibraryAction::Remove(name) => {
                if self.remove_library(&name)
                    && let Some(d) = self.prefs.draft.as_mut()
                {
                    d.lib_order.retain(|n| n != &name);
                    d.file_order.retain(|n| n != &name);
                    d.new_job_libraries.retain(|n| n != &name);
                }
            }
            LibraryAction::OpenFolder(dir) => {
                let shown = match self.files.folders.as_mut() {
                    Some(f) => f.show_folder(&dir),
                    None => Err("no file manager is available here".to_owned()),
                };
                if let Err(e) = shown {
                    self.msgs.push(
                        Severity::Error,
                        code::SHOW_FOLDER_FAILED,
                        format!("{dir}: the folder cannot be shown: {e}"),
                        None,
                        None,
                    );
                }
            }
        }
    }

    /// The tool libraries in the Preferences' order (M2i.9): those it names, then the others
    /// as they are listed (by file).
    pub fn ordered_libraries(&self) -> Vec<&crate::libraries::LibraryView> {
        let all = self.libraries();
        let mut out: Vec<&crate::libraries::LibraryView> = self
            .prefs
            .prefs
            .library_order
            .iter()
            .filter_map(|n| all.iter().find(|l| &l.name == n))
            .collect();
        for l in all {
            if !out.iter().any(|o| o.name == l.name) {
                out.push(l);
            }
        }
        out
    }

    /// The `libraries` a new job starts with (M2i.9): the Preferences' defaults that are
    /// libraries here, in the order the Preferences keep them (the order the libraries are
    /// listed in is presentation only and never reaches a job). A default that is not a library
    /// here is a start-up notice ([`Shell::check_default_libraries`]) and is left out.
    pub(crate) fn new_job_libraries(&self) -> Vec<String> {
        self.prefs
            .prefs
            .libraries
            .iter()
            .filter(|n| self.library(n).is_some())
            .cloned()
            .collect()
    }

    /// At start, once the libraries are read: a default library of a new job that is not one
    /// here is a notice (a new job starts without it).
    pub(crate) fn check_default_libraries(&mut self) {
        let missing: Vec<String> = self
            .prefs
            .prefs
            .libraries
            .iter()
            .filter(|n| self.library(n).is_none())
            .cloned()
            .collect();
        for name in missing {
            self.notice(format!(
                "the default tool library `{name}` of a new job is not one of your tool \
                 libraries; a new job starts without it until the default is changed"
            ));
        }
    }
}

/// A choice in a field row, labelled `label` for accessibility; `options` are (value, text).
fn choice(ui: &mut Ui, label: &str, options: &[(String, String)], chosen: &mut String) {
    let shown = options
        .iter()
        .find(|(v, _)| v == chosen)
        .map(|(_, t)| t.clone())
        .unwrap_or_else(|| format!("{chosen} (not in the library)"));
    theme::field_row(ui, theme::FieldRow::new(label), |ui, w| {
        let r = egui::ComboBox::from_id_salt(("prefs", label))
            .selected_text(&shown)
            .width(w)
            .wrap()
            .show_ui(ui, |ui| {
                for (value, text) in options {
                    ui.selectable_value(chosen, value.clone(), text);
                }
            });
        let label = label.to_owned();
        r.response.widget_info(move || {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label.clone());
            info.current_text_value = Some(shown.clone());
            info
        });
    });
}

fn units_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft, problem: Option<&str>) {
    if !f.show(UNITS) {
        return;
    }
    let options: Vec<(String, String)> = Units::ALL
        .iter()
        .map(|u| (u.key().to_owned(), u.text().to_owned()))
        .collect();
    let mut key = draft.units.key().to_owned();
    choice(ui, UNITS, &options, &mut key);
    if let Some(u) = Units::of_key(&key) {
        draft.units = u;
    }
    if let Some(p) = problem {
        theme::status(ui, theme::Severity::Error, p);
    }
}

fn appearance_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft) {
    if f.show(TOOLTIPS) {
        let options: Vec<(String, String)> = Tooltips::ALL
            .iter()
            .map(|t| (t.key().to_owned(), t.text().to_owned()))
            .collect();
        let mut key = draft.tooltips.key().to_owned();
        choice(ui, TOOLTIPS, &options, &mut key);
        if let Some(t) = Tooltips::of_key(&key) {
            draft.tooltips = t;
        }
    }
    if f.show(HINTS) {
        theme::field_row(
            ui,
            theme::FieldRow::new(HINTS)
                .about("What an editor's field is for, at the start of its tooltip"),
            |ui, _| {
                let r = ui.add(egui::Checkbox::without_text(&mut draft.hints));
                let value = draft.hints;
                r.widget_info(move || {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, value, HINTS)
                });
            },
        );
    }
}

fn machine_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft, machines: &[Value]) {
    if f.show(MACHINE) {
        let ids: Vec<String> = machines
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        let first = ids.first().map(String::as_str).unwrap_or("none");
        let mut options = vec![(String::new(), format!("{FIRST_MACHINE} ({first})"))];
        options.extend(ids.iter().map(|id| (id.clone(), id.clone())));
        choice(ui, MACHINE, &options, &mut draft.machine);
    }
    if f.show(groups::MACHINE_LIST) {
        groups::machine_list(ui, machines);
    }
    if f.show(crate::send::SENDER) {
        sender_row(ui, draft);
    }
}

/// The G-code sender's command line (M2k.1), with its error under it.
fn sender_row(ui: &mut Ui, draft: &mut Draft) {
    let problem = draft.sender().err();
    theme::field_row(
        ui,
        theme::FieldRow::new(crate::send::SENDER).about(
            "The program Send to machine starts with the verified program's file, and its \
             arguments: {file} goes where the file does. Quote a path with spaces; it is \
             started directly, without a shell. Empty: none",
        ),
        |ui, w| {
            ui.vertical(|ui| {
                theme::text_edit(
                    ui,
                    &mut draft.sender,
                    crate::send::SENDER,
                    "sender {file}",
                    w,
                );
                if let Some(e) = &problem {
                    theme::status(ui, theme::Severity::Error, e);
                }
            });
        },
    );
}

fn new_job_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft) {
    if f.show(MATERIAL) {
        material_rows(ui, draft);
    }
    // M2i.12: the origin and the Fit margin.
    if f.show(new_job::ORIGIN) {
        let mut options = vec![(String::new(), new_job::ASKED.to_owned())];
        options.extend(OriginPref::all().into_iter().map(|o| (o.key(), o.text())));
        choice(ui, new_job::ORIGIN, &options, &mut draft.origin);
    }
    if f.show(new_job::FIT_MARGIN) {
        let margin = format!("{} ({})", new_job::FIT_MARGIN, draft.units.length());
        theme::field_row(
            ui,
            theme::FieldRow::new(&margin)
                .about("The margin Fit to part starts with, on every side of the part"),
            |ui, w| {
                theme::text_edit(ui, &mut draft.fit_margin, &margin, "0", w);
            },
        );
    }
}

/// The default material, and its kind or name when it has one.
fn material_rows(ui: &mut Ui, draft: &mut Draft) {
    let mut options = vec![(String::new(), NO_MATERIAL.to_owned())];
    options.extend(
        StockMaterial::KEYS
            .iter()
            .map(|k| ((*k).to_owned(), crate::labels::MATERIAL.text(k).to_owned())),
    );
    choice(ui, MATERIAL, &options, &mut draft.material);
    if matches!(draft.material.as_str(), "plastic" | "wood" | "other") {
        // A plastic's or a wood's kind is optional (M2h.2); another material needs a name.
        let other = draft.material == "other";
        let hint = if other {
            "The material's name, as the tool presets name it"
        } else {
            "Its kind, as the tool presets name it: PMMA, MDF; empty for any"
        };
        let placeholder = if other { "required" } else { "any" };
        theme::field_row(
            ui,
            theme::FieldRow::new(MATERIAL_NAME)
                .about(hint)
                .required(other),
            |ui, w| {
                theme::text_edit(ui, &mut draft.material_name, MATERIAL_NAME, placeholder, w);
            },
        );
    }
}

fn general_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft) {
    // M2i.12: the last job at start.
    if f.show(new_job::OPEN_LAST) {
        theme::field_row(
            ui,
            theme::FieldRow::new(new_job::OPEN_LAST)
                .about("At start, the newest job of the recent files opens"),
            |ui, _| {
                let r = ui.add(egui::Checkbox::without_text(&mut draft.open_last));
                let value = draft.open_last;
                r.widget_info(move || {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        true,
                        value,
                        new_job::OPEN_LAST,
                    )
                });
            },
        );
    }
    if f.show(AUTOSAVE) {
        autosave_row(ui, draft);
    }
}

/// The autosave interval (M2i.10).
fn autosave_row(ui: &mut Ui, draft: &mut Draft) {
    let mut options: Vec<(String, String)> = AUTOSAVE_CHOICES
        .iter()
        .map(|m| (m.to_string(), autosave_text(*m)))
        .collect();
    // A stored interval that is not one of the choices stays one.
    if !AUTOSAVE_CHOICES.contains(&draft.autosave_minutes) {
        let m = draft.autosave_minutes;
        options.push((m.to_string(), autosave_text(m)));
    }
    let mut key = draft.autosave_minutes.to_string();
    choice(ui, AUTOSAVE, &options, &mut key);
    if let Ok(m) = key.parse() {
        draft.autosave_minutes = m;
    }
}

/// A number typed in a field row labelled `label`, its unit after it.
fn number_row(ui: &mut Ui, label: &str, unit: &str, about: &str, text: &mut String) {
    let full = format!("{label} ({unit})");
    theme::field_row(ui, theme::FieldRow::new(&full).about(about), |ui, w| {
        theme::text_edit(ui, text, &full, "none", w);
    });
}

/// The defaults of new operations (M2i.11), under the *New jobs* group.
fn new_op_rows(ui: &mut Ui, f: &mut Filter<'_>, draft: &mut Draft) {
    let length = draft.units.length();
    let op = &mut draft.op;
    let any = [
        new_op::RETRACT,
        new_op::ENTRY,
        new_op::LEAD_IN,
        new_op::LEAD_OUT,
        new_op::ALLOWANCE_XY,
        new_op::ALLOWANCE_Z,
        new_op::STEPOVER,
    ]
    .iter()
    .any(|l| {
        groups::ROWS
            .iter()
            .any(|r| r.label == *l && groups::matches(f.query(), r))
    });
    if !any {
        return;
    }
    ui.add_space(theme::space::S);
    ui.label(egui::RichText::new("New operations").strong())
        .on_hover_text(
            "What a new operation's editor starts with, where the operation has the field; each \
             such field says \"from your preferences\". The job keeps the values: an operation \
             already in a job and its program never change with them.",
        );
    if f.show(new_op::RETRACT) {
        let mut options = vec![(String::new(), new_op::KIND_DEFAULT.to_owned())];
        options.extend(new_op::RetractPref::ALL.iter().map(|r| {
            (
                r.key().to_owned(),
                crate::labels::RETRACT.text(r.key()).to_owned(),
            )
        }));
        choice(ui, new_op::RETRACT, &options, &mut op.retract);
    }
    if f.show(new_op::ENTRY) {
        let mut options = vec![(String::new(), new_op::KIND_DEFAULT.to_owned())];
        options.extend(
            ["plunge", "ramp", "helix"]
                .iter()
                .map(|k| ((*k).to_owned(), crate::labels::ENTRY.text(k).to_owned())),
        );
        choice(ui, new_op::ENTRY, &options, &mut op.entry);
        if matches!(op.entry.as_str(), "ramp" | "helix") {
            number_row(
                ui,
                new_op::ENTRY_ANGLE,
                "deg",
                "The slope down into material: above 0, at most 90 and at most the tool's max \
                 ramp angle",
                &mut op.entry_angle,
            );
        }
        if op.entry == "helix" {
            number_row(
                ui,
                new_op::ENTRY_RADIUS,
                length,
                "The spiral's radius: below the tool radius, so the helix leaves no core",
                &mut op.entry_r,
            );
        }
    }
    for (label, size_label, kind, size) in [
        (
            new_op::LEAD_IN,
            new_op::LEAD_IN_SIZE,
            &mut op.lead_in,
            &mut op.lead_in_size,
        ),
        (
            new_op::LEAD_OUT,
            new_op::LEAD_OUT_SIZE,
            &mut op.lead_out,
            &mut op.lead_out_size,
        ),
    ] {
        if !f.show(label) {
            continue;
        }
        let mut options = vec![(String::new(), "None".to_owned())];
        options.extend(
            ["arc", "line"]
                .iter()
                .map(|k| ((*k).to_owned(), crate::labels::LEAD.text(k).to_owned())),
        );
        choice(ui, label, &options, kind);
        if !kind.is_empty() {
            let what = if kind == "arc" {
                "The tangent arc's radius"
            } else {
                "The tangent line's length"
            };
            number_row(ui, size_label, length, what, size);
        }
    }
    if f.show(new_op::ALLOWANCE_XY) {
        number_row(
            ui,
            new_op::ALLOWANCE_XY,
            length,
            "Material left on the walls; empty: 0",
            &mut op.allowance_xy,
        );
    }
    if f.show(new_op::ALLOWANCE_Z) {
        number_row(
            ui,
            new_op::ALLOWANCE_Z,
            length,
            "Material left on the floors; empty: 0",
            &mut op.allowance_z,
        );
    }
    if f.show(new_op::STEPOVER) {
        theme::field_row(
            ui,
            theme::FieldRow::new(new_op::STEPOVER).about(
                "A share of the tool diameter, for facing, pocket, Z-level roughing and raster \
                 finishing; a tool's feed preset for the stock material goes first",
            ),
            |ui, w| {
                theme::text_edit(ui, &mut op.stepover, new_op::STEPOVER, "none", w);
            },
        );
    }
}

/// The *Files and folders* group's rows; the button clicked, if one was.
fn folder_rows(
    ui: &mut Ui,
    f: &mut Filter<'_>,
    draft: &mut Draft,
    dialog: Result<(), &str>,
    config: Option<&str>,
) -> Option<Answer> {
    let mut answer = None;
    let rows = [
        (
            Folder::Jobs,
            groups::JOBS_FOLDER,
            CHOOSE_JOBS,
            CLEAR_JOBS,
            "Open… and Save as… of a new job start here",
        ),
        (
            Folder::Parts,
            groups::PARTS_FOLDER,
            CHOOSE_PARTS,
            CLEAR_PARTS,
            "Import part… starts here",
        ),
    ];
    for (which, label, choose, clear, what) in rows {
        if !f.show(label) {
            continue;
        }
        let slot = match which {
            Folder::Jobs => &mut draft.jobs_folder,
            Folder::Parts => &mut draft.parts_folder,
        };
        let shown = slot
            .clone()
            .unwrap_or_else(|| "Not set: beside the last file used".to_owned());
        theme::field_row(ui, theme::FieldRow::new(label).about(what), |ui, _| {
            ui.vertical(|ui| {
                ui.add(egui::Label::new(&shown).wrap());
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(dialog.is_ok(), ActionButton::new(choose).small());
                    let r = match dialog {
                        Ok(()) => r.on_hover_text("Picks the folder in the folder dialog"),
                        Err(why) => r.on_disabled_hover_text(why),
                    };
                    if r.clicked() {
                        answer = Some(Answer::Choose(which));
                    }
                    let set = slot.is_some();
                    let r = ui
                        .add_enabled(set, ActionButton::new(clear).small())
                        .on_hover_text("The dialogs start beside the last file used again")
                        .on_disabled_hover_text("No folder is set");
                    if r.clicked() {
                        *slot = None;
                    }
                });
            });
        });
    }
    if f.show(groups::CONFIG_FOLDER)
        && let Some(a) = groups::folder_row(
            ui,
            groups::CONFIG_FOLDER,
            groups::OPEN_CONFIG_FOLDER,
            config.map(str::to_owned),
        )
    {
        answer = Some(Answer::Library(a));
    }
    answer
}

#[cfg(test)]
mod tests;
