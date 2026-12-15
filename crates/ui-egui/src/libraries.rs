//! The user's tool libraries in the shell (M2i.6, D119; architecture §9.1): the
//! `pathcraft.tools/1` files of `tool-libraries/` in the front end's settings store
//! ([`crate::files::Settings`], the desktop app's configuration directory).
//!
//! Which files are libraries and what each is called is the engine's decision
//! (`pathcraft_engine::libraries`, the one the CLI and MCP server use): a library goes by its
//! `name`, the value a job tool's `library` holds; a file that is no valid library, or that
//! carries the name of an earlier one, is a start-up notice naming it and is left as it is.
//! Every store is checked first (`tools.check`) and written to the library's own file; a new
//! library's file is named after it (`My tools` → `tool-libraries/my-tools.json`).
//!
//! **The one library of older installations** (`tools.json`, beside the folder) is copied
//! into the folder once, called "My tools" unless it has a name, to a file and under a name no
//! library of the folder has, with a notice; the old file is never written or removed. That
//! the copy was made is noted beside it (`tools.json.copied`), not read off the folder: while
//! the old file is there without the note, every start makes the copy, or says in a notice why
//! it could not (the file cannot be read, or is no library), so its tools never drop out of
//! sight without a word. A copy that cannot be written is still shown, and the next start
//! tries again; a folder that already holds the copy is only noted.
//!
//! **A fresh installation** (neither the folder nor the old file) shows the demo tools
//! (`tools.load` without a library) as the library "My tools", stored with its first change.
//!
//! The shell's API over them: [`Shell::libraries`], [`Shell::library`],
//! `store_library_tools`, `add_library`, `rename_library` and `reload_libraries`. The
//! single-library actions of `tool_library` work on one library, the first until another is
//! shown, and stay on it when libraries are added.

use crate::Shell;
use crate::messages::code;
use crate::tool_library::Origin;
use crate::tool_library::TOOLS_SCHEMA;
use pathcraft_engine::Severity;
use pathcraft_engine::libraries::LEGACY_FILE;
use pathcraft_engine::libraries::LEGACY_MARKER;
use pathcraft_engine::libraries::LEGACY_MARKER_TEXT;
use pathcraft_engine::libraries::LEGACY_NAME;
use pathcraft_engine::libraries::LIBRARY_DIR;
use pathcraft_engine::libraries::LibraryFile;
use pathcraft_engine::libraries::LoadedLibrary;
use serde_json::Value;
use serde_json::json;

/// The most names a removed library's file is tried under before the removal is refused
/// (`<file>.removed`, then `.removed.1` and on).
pub const MAX_SET_ASIDE: usize = 100;

/// One library as the shell shows it. Its key is `name`: the value a job tool's `library` and
/// a job's `libraries` hold, unique among the libraries loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryView {
    pub name: String,
    /// Its settings name, `tool-libraries/<file>.json`; `None` while it is not stored (the
    /// demo library of a fresh installation, until its first change).
    pub file: Option<String>,
    /// Its tools as `tools.load` and `tools.check` hand them out
    /// (`{ id, tool, presets, demo, notes, group }`).
    pub tools: Vec<Value>,
    /// Its laser heads, written back with every store.
    pub lasers: Vec<Value>,
    /// False when it cannot be stored (no settings store).
    pub writable: bool,
    pub origin: Origin,
}

impl LibraryView {
    /// The library file's JSON with `tools` in place of its tools.
    fn document(&self, name: &str, tools: &[Value]) -> Value {
        let mut library = json!({ "schema": TOOLS_SCHEMA, "name": name, "tools": tools });
        if !self.lasers.is_empty() {
            library["lasers"] = json!(self.lasers);
        }
        library
    }
}

/// The settings name of the file `file` of the folder.
fn in_folder(file: &str) -> String {
    format!("{LIBRARY_DIR}/{file}")
}

fn list(library: &Value, key: &str) -> Vec<Value> {
    library[key].as_array().cloned().unwrap_or_default()
}

impl Shell {
    /// The libraries, in the order of their file names (one not stored yet comes first).
    pub fn libraries(&self) -> &[LibraryView] {
        &self.libraries
    }

    /// The library called `name`.
    pub fn library(&self, name: &str) -> Option<&LibraryView> {
        self.libraries.iter().find(|l| l.name == name)
    }

    fn library_view(&self, lib: LoadedLibrary, file: Option<String>) -> LibraryView {
        let v = serde_json::to_value(&lib.library).unwrap_or(Value::Null);
        LibraryView {
            name: lib.name,
            file,
            tools: list(&v, "tools"),
            lasers: list(&v, "lasers"),
            writable: self.files.settings.is_some(),
            origin: Origin::Stored,
        }
    }

    /// The library the single-library actions and the window work on: the one shown so far
    /// while it is there, else the first.
    fn shown_library(&self) -> Option<&LibraryView> {
        self.library_shown
            .as_deref()
            .and_then(|n| self.library(n))
            .or_else(|| self.libraries.first())
    }

    /// Makes `name` the library the single-library actions and the window work on.
    pub(crate) fn show_library(&mut self, name: &str) {
        if self.library(name).is_some() {
            self.library_shown = Some(name.to_owned());
            self.show_first();
        }
    }

    /// Shows that library to the single-library actions, and every library to the window
    /// (`tool_library::window`): its tree is built from these views.
    fn show_first(&mut self) {
        self.library.views = self
            .libraries
            .iter()
            .map(|l| crate::tool_library::window::LibraryView {
                name: l.name.clone(),
                tools: l.tools.clone(),
            })
            .collect();
        self.library.revision = self.library.revision.wrapping_add(1);
        match self.shown_library().cloned() {
            Some(l) => {
                self.library.tools = l.tools;
                self.library.lasers = l.lasers;
                self.library.origin = l.origin;
                self.library_shown = Some(l.name);
            }
            None => {
                self.library.tools.clear();
                self.library.lasers.clear();
                self.library_shown = None;
            }
        }
        // What the Tool choice offers follows the libraries and the one shown (M2i.8).
        self.update_offered();
    }

    /// The demo tools of a fresh installation as the library "My tools", not stored yet.
    fn demo_library(&mut self) {
        match self.call("tools.load", json!({})) {
            Ok(v) => {
                let library = &v["value"]["library"];
                self.libraries = vec![LibraryView {
                    name: LEGACY_NAME.to_owned(),
                    file: None,
                    tools: list(library, "tools"),
                    lasers: list(library, "lasers"),
                    writable: self.files.settings.is_some(),
                    origin: Origin::Demo,
                }];
                self.library.origin = Origin::Demo;
            }
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                self.notice(format!("the demo tools cannot be read: {}", e.message));
            }
        }
    }

    /// Reads the libraries: the folder's files, the old `tools.json` copied into it if that
    /// is still to be done, or the demo tools of a fresh installation. What is not used is a
    /// notice.
    pub fn reload_libraries(&mut self) {
        self.libraries.clear();
        self.library.origin = Origin::Stored;
        let Some(settings) = &self.files.settings else {
            self.demo_library();
            self.show_first();
            return;
        };
        let old = settings.load(LEGACY_FILE);
        let copied = settings.load(LEGACY_MARKER);
        let (files, has_folder, folder_error) = match settings.names(LIBRARY_DIR) {
            Err(e) => (Vec::new(), true, Some(e)),
            Ok(None) => (Vec::new(), false, None),
            Ok(Some(mut names)) => {
                names.retain(|n| {
                    n.rsplit_once('.')
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("json"))
                });
                names.sort();
                // The engine reads at most its cap and says how many there are; none past it
                // is loaded.
                let files: Vec<LibraryFile> = names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        let source = in_folder(n);
                        let bytes = if i < pathcraft_engine::libraries::MAX_LIBRARY_FILES {
                            settings
                                .load(&source)
                                .and_then(|b| b.ok_or_else(|| "the file is gone".to_owned()))
                        } else {
                            Err("not read".to_owned())
                        };
                        LibraryFile { source, bytes }
                    })
                    .collect();
                (files, true, None)
            }
        };
        let mut unusable = !files.is_empty();
        if let Some(e) = folder_error {
            unusable = true;
            self.notice(format!(
                "the tool libraries ({LIBRARY_DIR}) cannot be read: {e}"
            ));
        }
        let set = pathcraft_engine::libraries::assemble(files);
        for lib in set.libraries {
            let file = lib.source.clone();
            let view = self.library_view(lib, Some(file));
            self.libraries.push(view);
        }
        for n in set.notices {
            self.notice(n);
        }
        // The old tools.json, while it is there and not noted as copied: the copy is made
        // now, or a notice says at every start why it could not be.
        let fresh = !has_folder && matches!(old, Ok(None));
        match (old, copied) {
            (Ok(None), _) | (_, Ok(Some(_))) => {}
            (Ok(Some(bytes)), Ok(None)) => {
                if !self.copy_old_library(bytes) {
                    unusable = true;
                }
            }
            (Err(e), _) | (_, Err(e)) => {
                unusable = true;
                self.notice(format!(
                    "the tool library {LEGACY_FILE} of an older PathCraft cannot be read \
                     ({e}): its tools are not shown and not copied to {LIBRARY_DIR}; the \
                     file is left as it is, and the next start tries again"
                ));
            }
        }
        if self.libraries.is_empty() {
            if fresh {
                self.demo_library();
            } else if unusable {
                self.library.origin = Origin::Unreadable;
            }
        }
        self.show_first();
        // The open job's copies follow their libraries (`library_link.rs`).
        self.refresh_from_libraries();
    }

    /// Notes beside the old `tools.json` that it was copied, so no later start copies it
    /// again.
    fn note_copied(&mut self) {
        let noted = match self.files.settings.as_mut() {
            Some(s) => s.store(LEGACY_MARKER, LEGACY_MARKER_TEXT.as_bytes()),
            None => Ok(()),
        };
        if let Err(e) = noted {
            self.notice(format!(
                "the copy of {LEGACY_FILE} could not be noted ({LEGACY_MARKER}: {e}); the \
                 next start may copy it again, under another name"
            ));
        }
    }

    /// The old `tools.json` (its bytes) becomes a library of the folder: copied to a file no
    /// library has, under a name no library has, and noted as copied; the old file is left
    /// as it is. False when its tools are not shown (it is no library).
    fn copy_old_library(&mut self, bytes: Vec<u8>) -> bool {
        let mut lib = match pathcraft_engine::libraries::legacy(LibraryFile {
            source: LEGACY_FILE.to_owned(),
            bytes: Ok(bytes),
        }) {
            Ok(lib) => lib,
            Err(why) => {
                self.notice(format!(
                    "the tool library of an older PathCraft cannot be read: {why}; it is \
                     not copied to {LIBRARY_DIR}, the file is left as it is, and the next \
                     start tries again"
                ));
                return false;
            }
        };
        // The folder holds the copy already (a start that stopped before noting it).
        let probe = self.library_view(lib.clone(), None);
        if self
            .libraries
            .iter()
            .any(|l| l.name == probe.name && l.tools == probe.tools && l.lasers == probe.lasers)
        {
            self.note_copied();
            return true;
        }
        let taken = |n: &str| self.libraries.iter().any(|l| l.name == n);
        let Some(name) = pathcraft_engine::libraries::legacy_name(&lib.name, &taken) else {
            self.notice(format!(
                "the tool library {LEGACY_FILE} is not copied to {LIBRARY_DIR}: its name \
                 `{}` is taken there; the next start tries again",
                lib.name
            ));
            return false;
        };
        lib.library.name = Some(name.clone());
        lib.name = name.clone();
        let text = lib.library.to_json();
        let stored = self
            .free_file(&name)
            .and_then(|file| match self.files.settings.as_mut() {
                Some(s) => s.store(&file, text.as_bytes()).map(|()| file),
                None => Err("no settings store".to_owned()),
            });
        match stored {
            Ok(file) => {
                let view = self.library_view(lib, Some(file.clone()));
                self.libraries.push(view);
                self.libraries.sort_by(|a, b| a.file.cmp(&b.file));
                self.note_copied();
                self.notice(format!(
                    "the tool library {LEGACY_FILE} was copied to {file} as the library \
                     `{name}`: tool libraries are the files of {LIBRARY_DIR} from here on. \
                     The old {LEGACY_FILE} is kept as it is and is not read any more"
                ));
            }
            Err(e) => {
                // Shown all the same; its first store, or the next start, writes the copy.
                let view = self.library_view(lib, None);
                self.libraries.insert(0, view);
                self.notice(format!(
                    "the tool library {LEGACY_FILE} could not be copied to {LIBRARY_DIR} \
                     ({e}); it is shown as the library `{name}`, and the next start tries \
                     again"
                ));
            }
        }
        true
    }

    fn library_error(&mut self, text: String) {
        self.msgs
            .push(Severity::Error, code::LIBRARY_NOT_SAVED, text, None, None);
    }

    /// A settings name in the folder for a library called `name` that no file has yet.
    fn free_file(&self, name: &str) -> Result<String, String> {
        let settings = self
            .files
            .settings
            .as_ref()
            .ok_or_else(|| "no settings store".to_owned())?;
        let there = settings.names(LIBRARY_DIR)?.unwrap_or_default();
        let taken = |stem: &str| {
            let file = format!("{stem}.json");
            there.iter().any(|n| n.eq_ignore_ascii_case(&file))
                || self
                    .libraries
                    .iter()
                    .any(|l| l.file.as_deref() == Some(in_folder(&file).as_str()))
        };
        pathcraft_engine::libraries::file_stem(name, &taken)
            .map(|stem| in_folder(&format!("{stem}.json")))
            .ok_or_else(|| format!("no free file name in {LIBRARY_DIR}"))
    }

    /// Checks `document` (`tools.check`) and writes it as the library at `index`, to its file
    /// or a new one; the library shown changes only when it is written.
    fn write_library(&mut self, index: usize, name: &str, document: Value, done: String) -> bool {
        if let Err(why) = self.library_kept() {
            self.library_error(why.to_owned());
            return false;
        }
        let Some(v) = self.act("tools.check", json!({ "library": document })) else {
            return false;
        };
        let text = v["value"]["text"].as_str().unwrap_or_default().to_owned();
        let file = match self.libraries.get(index).and_then(|l| l.file.clone()) {
            Some(f) => Ok(f),
            None => self.free_file(name),
        };
        let stored = file.and_then(|f| match self.files.settings.as_mut() {
            Some(s) => s.store(&f, text.as_bytes()).map(|()| f),
            None => Err("no settings store".to_owned()),
        });
        let file = match stored {
            Ok(f) => f,
            Err(e) => {
                self.library_error(format!("the tool library was not saved: {e}"));
                return false;
            }
        };
        let library = &v["value"]["library"];
        let view = LibraryView {
            name: name.to_owned(),
            file: Some(file),
            tools: list(library, "tools"),
            lasers: list(library, "lasers"),
            writable: true,
            origin: Origin::Stored,
        };
        match self.libraries.get_mut(index) {
            Some(l) => *l = view,
            None => self.libraries.push(view),
        }
        // The order of the next start: by file name.
        self.libraries.sort_by(|a, b| a.file.cmp(&b.file));
        self.show_first();
        self.msgs
            .push(Severity::Info, code::LIBRARY_SAVED, done, None, None);
        // The open job's copies follow their library (`library_link.rs`).
        if !self.linking {
            self.refresh_from_libraries();
        }
        true
    }

    /// Stores `tools` as the tools of the library `name`, checked first (`tools.check`).
    /// False, with the error shown and the library as it was, when the check or the write
    /// fails or there is no such library; `done` is the message of a success.
    pub fn store_library_tools(&mut self, name: &str, tools: Vec<Value>, done: String) -> bool {
        let Some(index) = self.libraries.iter().position(|l| l.name == name) else {
            self.library_error(format!("there is no tool library `{name}`"));
            return false;
        };
        let document = match self.libraries.get(index) {
            Some(l) => l.document(name, &tools),
            None => return false,
        };
        self.write_library(index, name, document, done)
    }

    /// The name of the library the single-library window and the Tool choice show ("My
    /// tools" before there is one).
    pub(crate) fn first_library_name(&self) -> String {
        self.shown_library()
            .map_or_else(|| LEGACY_NAME.to_owned(), |l| l.name.clone())
    }

    /// The library `name` as a library file's JSON with `tools` in place of its tools (what
    /// `tools.check` is asked); a library that is not there is an empty one of that name.
    pub(crate) fn library_document(&self, name: &str, tools: &[Value]) -> Value {
        match self.library(name) {
            Some(l) => l.document(name, tools),
            None => json!({ "schema": TOOLS_SCHEMA, "name": name, "tools": tools }),
        }
    }

    /// The first library as a library file's JSON (the export's); an empty library when there
    /// is none.
    pub(crate) fn first_library_document(&self) -> Value {
        match self.shown_library() {
            Some(l) => l.document(&l.name, &l.tools),
            None => json!({ "schema": TOOLS_SCHEMA, "name": LEGACY_NAME, "tools": [] }),
        }
    }

    /// Stores `tools` as the first library's, making "My tools" when there is none yet (the
    /// single-library actions' store).
    pub(crate) fn store_first_library(&mut self, tools: Vec<Value>, done: String) -> bool {
        match self.shown_library().map(|l| l.name.clone()) {
            Some(name) => self.store_library_tools(&name, tools, done),
            None => {
                let document = json!({
                    "schema": TOOLS_SCHEMA, "name": LEGACY_NAME, "tools": tools
                });
                self.write_library(0, LEGACY_NAME, document, done)
            }
        }
    }

    /// Why `name` cannot be a new library's name: another library has it.
    fn name_taken(&mut self, name: &str) -> bool {
        if self.library(name).is_some() {
            self.library_error(format!(
                "there is a tool library `{name}` already; library names are unique"
            ));
            return true;
        }
        false
    }

    /// Removes the library `name` from the list (M2i.9): its file is set aside, renamed to
    /// `<file>.removed` (else `.removed.1` and on, up to [`MAX_SET_ASIDE`]; never over a file
    /// that is there), so it is no library any more and can be recovered by hand. Jobs that use
    /// it keep their own copies of its tools (D119). False, with the error shown and the
    /// library kept in the list, when it is not stored, no free name is left or the rename
    /// fails.
    pub fn remove_library(&mut self, name: &str) -> bool {
        let Some(file) = self.library(name).map(|l| l.file.clone()) else {
            self.library_error(format!("there is no tool library `{name}`"));
            return false;
        };
        let Some(file) = file else {
            self.library_error(format!(
                "the tool library `{name}` is not stored in a file yet: there is nothing to \
                 set aside"
            ));
            return false;
        };
        let Some(settings) = self.files.settings.as_mut() else {
            self.library_error("no settings store here: nothing is set aside".to_owned());
            return false;
        };
        // The folder's names, listed once (no file is read to see whether it is there); the
        // rename itself still refuses a name that is there by then.
        let taken: Vec<String> = match settings.names(LIBRARY_DIR) {
            Ok(names) => names
                .unwrap_or_default()
                .iter()
                .map(|n| in_folder(n))
                .collect(),
            Err(e) => {
                self.library_error(format!("the tool library `{name}` was not removed: {e}"));
                return false;
            }
        };
        let free = (0..MAX_SET_ASIDE)
            .map(|i| match i {
                0 => format!("{file}.removed"),
                n => format!("{file}.removed.{n}"),
            })
            .find(|to| !taken.contains(to));
        let Some(to) = free else {
            self.library_error(format!(
                "the tool library `{name}` was not removed: {file}.removed and its {} \
                 numbered names are taken; move some away and try again",
                MAX_SET_ASIDE - 1
            ));
            return false;
        };
        if let Err(e) = settings.rename(&file, &to) {
            self.library_error(format!("the tool library `{name}` was not removed: {e}"));
            return false;
        }
        self.libraries.retain(|l| l.name != name);
        self.show_first();
        self.msgs.push(
            Severity::Info,
            code::LIBRARY_SAVED,
            format!(
                "tool library `{name}` removed: its file is set aside as {to}; jobs that use \
                 it keep their own copies of its tools"
            ),
            None,
            None,
        );
        true
    }

    /// A new, empty library called `name`, stored in a file named after it. False, with the
    /// error shown, when the name is taken or no valid name, or the file cannot be written.
    pub fn add_library(&mut self, name: &str) -> bool {
        if self.name_taken(name) {
            return false;
        }
        let document = json!({ "schema": TOOLS_SCHEMA, "name": name, "tools": [] });
        let index = self.libraries.len();
        self.write_library(
            index,
            name,
            document,
            format!("tool library `{name}` added"),
        )
    }

    /// The library `old` called `new` from here on, in its file. Job tools that name `old`
    /// keep that name: they are the caller's to follow. False, with the error shown, when
    /// there is no `old`, `new` is taken or no valid name, or the file cannot be written.
    pub fn rename_library(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return self.library(old).is_some();
        }
        let Some(index) = self.libraries.iter().position(|l| l.name == old) else {
            self.library_error(format!("there is no tool library `{old}`"));
            return false;
        };
        if self.name_taken(new) {
            return false;
        }
        let document = match self.libraries.get(index) {
            Some(l) => l.document(new, &l.tools),
            None => return false,
        };
        if self.library_shown.as_deref() == Some(old) {
            self.library_shown = Some(new.to_owned());
        }
        let renamed = self.write_library(
            index,
            new,
            document,
            format!("tool library `{old}` renamed to `{new}`"),
        );
        if !renamed && self.library_shown.as_deref() == Some(new) {
            self.library_shown = Some(old.to_owned());
        }
        renamed
    }
}

#[cfg(test)]
mod tests;
