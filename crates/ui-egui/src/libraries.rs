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
//! into the folder once, as `my-tools.json` and called "My tools" unless it has a name, with
//! a notice; the old file is never written or removed. "Once" is the folder's existence: a
//! user who later empties the folder does not get the copy back. When the copy cannot be
//! written the library is still shown, and the next start tries again; an old file that is no
//! library is a notice and nothing is copied.
//!
//! **A fresh installation** (neither the folder nor the old file) shows the demo tools
//! (`tools.load` without a library) as the library "My tools", stored with its first change.
//!
//! The shell's API over them: [`Shell::libraries`], [`Shell::library`],
//! `store_library_tools`, `add_library`, `rename_library` and `reload_libraries`. The
//! single-library actions of `tool_library` work on the first library.

use crate::Shell;
use crate::messages::code;
use crate::tool_library::Origin;
use crate::tool_library::TOOLS_SCHEMA;
use pathcraft_engine::Severity;
use pathcraft_engine::libraries::LEGACY_FILE;
use pathcraft_engine::libraries::LEGACY_NAME;
use pathcraft_engine::libraries::LIBRARY_DIR;
use pathcraft_engine::libraries::LibraryFile;
use pathcraft_engine::libraries::LoadedLibrary;
use serde_json::Value;
use serde_json::json;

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

    /// The first library as the single-library actions and the window see it.
    fn show_first(&mut self) {
        match self.libraries.first() {
            Some(l) => {
                self.library.tools = l.tools.clone();
                self.library.lasers = l.lasers.clone();
                self.library.origin = l.origin;
            }
            None => {
                self.library.tools.clear();
                self.library.lasers.clear();
            }
        }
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

    /// Reads the libraries: the folder's files, the old `tools.json` copied into it once, or
    /// the demo tools of a fresh installation. What is not used is a notice.
    pub fn reload_libraries(&mut self) {
        self.libraries.clear();
        self.library.origin = Origin::Stored;
        let Some(settings) = &self.files.settings else {
            self.demo_library();
            self.show_first();
            return;
        };
        let names = match settings.names(LIBRARY_DIR) {
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                self.notice(format!(
                    "the tool libraries ({LIBRARY_DIR}) cannot be read: {e}"
                ));
                return;
            }
            Ok(None) => {
                match settings.load(LEGACY_FILE) {
                    Ok(None) => self.demo_library(),
                    old => self.copy_old_library(old),
                }
                self.show_first();
                return;
            }
            Ok(Some(names)) => names,
        };
        let mut names = names;
        names.retain(|n| {
            n.rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("json"))
        });
        names.sort();
        // The engine reads at most its cap and says how many there are; none past it is
        // loaded.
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
        let unusable = !files.is_empty();
        let set = pathcraft_engine::libraries::assemble(files);
        for lib in set.libraries {
            let file = lib.source.clone();
            let view = self.library_view(lib, Some(file));
            self.libraries.push(view);
        }
        if self.libraries.is_empty() && unusable {
            self.library.origin = Origin::Unreadable;
        }
        for n in set.notices {
            self.notice(n);
        }
        self.refresh_from_libraries();
        self.show_first();
    }

    /// The old `tools.json` (as the settings store read it) becomes the first library of the
    /// folder: copied once, the old file left as it is.
    fn copy_old_library(&mut self, old: Result<Option<Vec<u8>>, String>) {
        let bytes = old.and_then(|b| b.ok_or_else(|| "the file is gone".to_owned()));
        let lib = match pathcraft_engine::libraries::legacy(LibraryFile {
            source: LEGACY_FILE.to_owned(),
            bytes,
        }) {
            Ok(lib) => lib,
            Err(why) => {
                self.library.origin = Origin::Unreadable;
                self.notice(format!(
                    "the tool library cannot be read: {why}; it is not copied to \
                     {LIBRARY_DIR}, the file is left as it is, and the library starts empty"
                ));
                return;
            }
        };
        let file = in_folder("my-tools.json");
        let text = lib.library.to_json();
        let stored = match self.files.settings.as_mut() {
            Some(s) => s.store(&file, text.as_bytes()),
            None => Err("no settings store".to_owned()),
        };
        let name = lib.name.clone();
        match stored {
            Ok(()) => {
                let view = self.library_view(lib, Some(file.clone()));
                self.libraries.push(view);
                self.notice(format!(
                    "the tool library {LEGACY_FILE} was copied to {file} as the library \
                     `{name}`: tool libraries are the files of {LIBRARY_DIR} from here on. \
                     The old {LEGACY_FILE} is kept as it is and is not read any more"
                ));
            }
            Err(e) => {
                // Shown all the same; its first store, or the next start, writes the copy.
                let view = self.library_view(lib, None);
                self.libraries.push(view);
                self.notice(format!(
                    "the tool library {LEGACY_FILE} could not be copied to {file} ({e}); it \
                     is shown as the library `{name}`, and the next start tries again"
                ));
            }
        }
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

    /// The name of the first library, the one the single-library window and the Tool choice
    /// show ("My tools" before there is one).
    pub(crate) fn first_library_name(&self) -> String {
        self.libraries
            .first()
            .map_or_else(|| LEGACY_NAME.to_owned(), |l| l.name.clone())
    }

    /// The first library as a library file's JSON (the export's); an empty library when there
    /// is none.
    pub(crate) fn first_library_document(&self) -> Value {
        match self.libraries.first() {
            Some(l) => l.document(&l.name, &l.tools),
            None => json!({ "schema": TOOLS_SCHEMA, "name": LEGACY_NAME, "tools": [] }),
        }
    }

    /// Stores `tools` as the first library's, making "My tools" when there is none yet (the
    /// single-library actions' store).
    pub(crate) fn store_first_library(&mut self, tools: Vec<Value>, done: String) -> bool {
        match self.libraries.first().map(|l| l.name.clone()) {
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
        self.write_library(
            index,
            new,
            document,
            format!("tool library `{old}` renamed to `{new}`"),
        )
    }
}

#[cfg(test)]
mod tests;
