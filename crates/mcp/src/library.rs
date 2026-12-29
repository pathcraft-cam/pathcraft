//! Where the front ends find the machine library and the examples, from whatever directory they
//! start in (M5.28; architecture §9, "Where the data comes from").
//!
//! The built-in machine library (`machines/*.json`) and examples (the corpus jobs with their part
//! files) are compiled into the binary, Deflate-compressed (`build.rs`); reading one inflates it
//! and needs no file. Their paths start
//! with [`BUILTIN`] (`builtin:examples/07-pocket-rect/job.json`), which [`WithBuiltins`] serves
//! read-only in front of a front end's own host.
//!
//! A machine id is looked up in this order, the first that has it winning:
//! 1. the explicit library: `--machines <dir>`, else `$PATHCRAFT_MACHINES`;
//! 2. the user's own machines: `machines/` in the configuration directory
//!    ([`config_dir_from`]);
//! 3. the built-in library.
//!
//! A machine that hides one of the same id lower in the order says so in `machine.list`
//! ([`MachineSource::shadows`]). A file that cannot be read or is no valid machine is a problem
//! naming the file; the others, the built-ins among them, still load.
//!
//! The examples are the job directories of `$PATHCRAFT_EXAMPLES` when it is set, else the
//! built-in ones.

use crate::host::MAX_READ_BYTES;
use crate::host::read_capped;
use pathcraft_engine::Host;
use pathcraft_engine::MachineSource;
use pathcraft_engine::libraries;
use pathcraft_engine::libraries::LibraryFile;
use pathcraft_engine::libraries::LibrarySet;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_job::OpKind;
use pathcraft_job::Workholding;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

/// The generated lists of the built-in files.
mod data {
    include!(concat!(env!("OUT_DIR"), "/builtin.rs"));
}

/// The prefix of a built-in file's path.
pub const BUILTIN: &str = "builtin:";

/// The most examples listed.
pub const MAX_EXAMPLES: usize = 64;

/// The most machine files read from one directory.
pub const MAX_MACHINE_FILES: usize = 1024;

/// The compressed bytes of a built-in file by its path without [`BUILTIN`]: `machines/<file>`
/// or `examples/<name>/<file>`.
fn packed(path: &str) -> Option<&'static [u8]> {
    if let Some(file) = path.strip_prefix("machines/") {
        return data::MACHINES
            .iter()
            .find(|(f, _)| *f == file)
            .map(|(_, b)| *b);
    }
    let (name, file) = path.strip_prefix("examples/")?.split_once('/')?;
    data::EXAMPLES
        .iter()
        .find(|(n, _)| *n == name)?
        .1
        .iter()
        .find(|(f, _)| *f == file)
        .map(|(_, b)| *b)
}

/// Inflates a built-in file, at most [`MAX_READ_BYTES`] as any file a host reads.
fn inflate(path: &str, packed: &[u8]) -> Result<Vec<u8>, String> {
    let limit = usize::try_from(MAX_READ_BYTES).unwrap_or(usize::MAX);
    miniz_oxide::inflate::decompress_to_vec_with_limit(packed, limit)
        .map_err(|e| format!("{BUILTIN}{path}: the built-in file cannot be inflated: {e}"))
}

/// A built-in file by its path without [`BUILTIN`] (`machines/<file>` or
/// `examples/<name>/<file>`); `None` when there is none.
pub fn builtin_file(path: &str) -> Option<Result<Vec<u8>, String>> {
    packed(path).map(|p| inflate(path, p))
}

/// Whether `path` names a built-in file (it starts with [`BUILTIN`]).
pub fn is_builtin(path: &str) -> bool {
    path.starts_with(BUILTIN)
}

/// A front end's host with the built-in files in front of it: a path that starts with
/// [`BUILTIN`] is read from the binary and never written; every other path goes to the host.
pub struct WithBuiltins<H>(pub H);

impl<H: Host> Host for WithBuiltins<H> {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        match path.strip_prefix(BUILTIN) {
            Some(rest) => builtin_file(rest).unwrap_or_else(|| {
                Err(format!(
                    "there is no built-in file {rest} (the built-in examples are \
                     {BUILTIN}examples/<name>/job.json)"
                ))
            }),
            None => self.0.read(path),
        }
    }

    fn absent(&self, path: &str) -> bool {
        !is_builtin(path) && self.0.absent(path)
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if is_builtin(path) {
            return Err(
                "the built-in files are read-only; save to a file of your own (Save as…)"
                    .to_owned(),
            );
        }
        self.0.write(path, bytes)
    }
}

/// An absolute directory from an environment variable; a relative one would depend on where
/// the program was started, so it is not used.
fn absolute_var(get: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    get(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The user's configuration directory (`get` reads an environment variable):
/// `$PATHCRAFT_CONFIG_DIR` when set, else the platform's: `$XDG_CONFIG_HOME` or `~/.config` on
/// Linux and the BSDs, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows, each
/// with `pathcraft` under it.
pub fn config_dir_from(get: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    if let Some(v) = get("PATHCRAFT_CONFIG_DIR").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(&v);
        return if p.is_absolute() {
            Ok(p)
        } else {
            Err(format!("PATHCRAFT_CONFIG_DIR {v} is not an absolute path"))
        };
    }
    let base = if cfg!(windows) {
        absolute_var(get, "APPDATA")
    } else if cfg!(target_os = "macos") {
        absolute_var(get, "HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        absolute_var(get, "XDG_CONFIG_HOME")
            .or_else(|| absolute_var(get, "HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("pathcraft")).ok_or_else(|| {
        "no configuration directory (no HOME, XDG_CONFIG_HOME or APPDATA); set \
         PATHCRAFT_CONFIG_DIR"
            .to_owned()
    })
}

/// The process environment, for [`config_dir_from`] and [`load_library`].
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The machine library and where each machine came from.
#[derive(Debug, Default)]
pub struct Library {
    pub machines: BTreeMap<String, Machine>,
    pub sources: BTreeMap<String, MachineSource>,
    /// Files that could not be read or are no valid machine, each naming its file.
    pub problems: Vec<String>,
}

impl Library {
    /// Adds a layer above those already in: a machine of an id already there hides it.
    fn layer(&mut self, machines: Vec<(String, Machine)>) {
        for (from, m) in machines {
            let mut shadows = Vec::new();
            if let Some(old) = self.sources.remove(&m.id) {
                shadows.push(old.from);
                shadows.extend(old.shadows);
            }
            self.sources
                .insert(m.id.clone(), MachineSource { from, shadows });
            self.machines.insert(m.id.clone(), m);
        }
    }
}

fn parse_machine(text: &[u8]) -> Result<Machine, String> {
    let text = std::str::from_utf8(text).map_err(|e| format!("not UTF-8 text: {e}"))?;
    Machine::from_json(text).map_err(|es| {
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// The built-in machine library, as `(source, machine)` with `builtin:machines/<file>`.
pub fn builtin_machines() -> (Vec<(String, Machine)>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (file, bytes) in data::MACHINES {
        let from = format!("{BUILTIN}machines/{file}");
        match inflate(&format!("machines/{file}"), bytes).and_then(|b| parse_machine(&b)) {
            Ok(m) => out.push((from, m)),
            Err(e) => problems.push(format!("{from}: {e}")),
        }
    }
    (out, problems)
}

/// Every `*.json` in `dir` as a machine definition, in file name order, with its path; a file
/// that cannot be read or is no valid machine is a problem naming it, as is a second file of
/// an id (the first by name is used).
pub fn machine_files(dir: &Path) -> (Vec<(String, Machine)>, Vec<String>) {
    let mut problems = Vec::new();
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect(),
        Err(e) => {
            problems.push(format!("machine library {}: {e}", dir.display()));
            return (Vec::new(), problems);
        }
    };
    paths.sort();
    if paths.len() > MAX_MACHINE_FILES {
        problems.push(format!(
            "machine library {}: {} machine files; the first {MAX_MACHINE_FILES} by name are read",
            dir.display(),
            paths.len()
        ));
        paths.truncate(MAX_MACHINE_FILES);
    }
    let mut out: Vec<(String, Machine)> = Vec::new();
    for p in paths {
        let shown = shown_in(dir, &p);
        match read_capped(&p).and_then(|b| parse_machine(&b)) {
            Ok(m) => match out.iter().find(|(_, o)| o.id == m.id) {
                Some((first, _)) => problems.push(format!(
                    "{shown}: machine id {} is also in {first}, which is used",
                    m.id
                )),
                None => out.push((shown, m)),
            },
            Err(e) => problems.push(format!("{shown}: {e}")),
        }
    }
    (out, problems)
}

/// How a machine file `path` of the library directory `dir` is named in `source`, `shadows` and
/// the problems: `dir` as it was given, then `/` and the file name, so that the same command
/// names the same file on every platform (`machines/my-router.json`, not `machines\my-router.json`
/// on Windows, where a `/` separates directories as well).
fn shown_in(dir: &Path, path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy());
    match name {
        Some(name) => {
            let dir = dir.display().to_string();
            format!("{}/{name}", dir.trim_end_matches(['/', '\\']))
        }
        None => path.display().to_string(),
    }
}

/// The machine library in the lookup order of the module docs. `given` is `--machines`; `get`
/// reads an environment variable (`PATHCRAFT_MACHINES`, and those of [`config_dir_from`]).
pub fn load_library(given: Option<String>, get: &dyn Fn(&str) -> Option<String>) -> Library {
    let mut lib = Library::default();
    let (builtins, problems) = builtin_machines();
    lib.problems.extend(problems);
    lib.layer(builtins);
    // The user's own machines; without a configuration directory there are none.
    if let Ok(dir) = config_dir_from(get) {
        let dir = dir.join("machines");
        if dir.exists() {
            let (user, problems) = machine_files(&dir);
            lib.problems.extend(problems);
            lib.layer(user);
        }
    }
    let explicit = given.or_else(|| get("PATHCRAFT_MACHINES").filter(|v| !v.is_empty()));
    if let Some(dir) = explicit {
        let (mine, problems) = machine_files(Path::new(&dir));
        lib.problems.extend(problems);
        lib.layer(mine);
    }
    lib
}

/// The user's tool libraries (D119, architecture §9.1) for the CLI and the MCP server, which
/// only read them: the `.json` files of `tool-libraries/` in the configuration directory
/// ([`config_dir_from`]), decided on by the engine (`pathcraft_engine::libraries::assemble`:
/// names, their uniqueness, the files that are no library). A `tools.json` beside the folder
/// that the desktop app has not copied into it yet (no `tools.json.copied` beside it) is read
/// where it is as one more library, "My tools" unless it has a name; nothing here writes.
/// Without a configuration directory, or with neither, there are no libraries. The notices
/// name each file not used.
pub fn load_tool_libraries(get: &dyn Fn(&str) -> Option<String>) -> LibrarySet {
    match config_dir_from(get) {
        Ok(dir) => tool_libraries_in(&dir),
        Err(_) => LibrarySet::default(),
    }
}

/// [`load_tool_libraries`] for the configuration directory `config`.
pub fn tool_libraries_in(config: &Path) -> LibrarySet {
    let file = |p: &Path| LibraryFile {
        source: p.display().to_string(),
        bytes: read_capped(p),
    };
    let dir = config.join(libraries::LIBRARY_DIR);
    let mut set = if dir.exists() {
        folder_libraries(&dir, &file)
    } else {
        LibrarySet::default()
    };
    let old = config.join(libraries::LEGACY_FILE);
    let copied = config.join(libraries::LEGACY_MARKER);
    if !crate::host::absent(&old) && crate::host::absent(&copied) {
        match libraries::legacy(file(&old)) {
            Ok(lib) => set = libraries::with_legacy(set, lib),
            Err(why) => set
                .notices
                .push(format!("{why}; the file is left as it is and not used")),
        }
    }
    set
}

/// The libraries among the `.json` files of the folder `dir`.
fn folder_libraries(dir: &Path, file: &dyn Fn(&Path) -> LibraryFile) -> LibrarySet {
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
            .collect(),
        Err(e) => {
            return LibrarySet {
                libraries: Vec::new(),
                notices: vec![format!("tool libraries {}: {e}", dir.display())],
            };
        }
    };
    // In the order the engine reads them, so that no file past its cap is opened; the engine
    // says how many there are.
    paths.sort_by_cached_key(|p| p.display().to_string());
    let files: Vec<LibraryFile> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i < libraries::MAX_LIBRARY_FILES {
                file(p)
            } else {
                LibraryFile {
                    source: p.display().to_string(),
                    bytes: Err("not read".to_owned()),
                }
            }
        })
        .collect();
    libraries::assemble(files)
}

/// What an example shows, for the start screen's groups (M2l.1), in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExampleKind {
    /// Facing, profiles, pockets, holes and chamfers on the table.
    Milling2d,
    /// Surfaces: z-level roughing, waterline and drop-cutter finishing.
    Surfaces3d,
    /// Engraving and V-carving, onto a surface too.
    Engraving,
    /// A laser burning lines and fills.
    Laser,
    /// The part turning on a rotary axis.
    Rotary,
    /// A job that does not read as a job (an example of `$PATHCRAFT_EXAMPLES`).
    Other,
}

impl ExampleKind {
    /// The heading of its group on the start screen.
    pub fn label(self) -> &'static str {
        match self {
            ExampleKind::Milling2d => "Faces, profiles, pockets and holes",
            ExampleKind::Surfaces3d => "3D surfaces",
            ExampleKind::Engraving => "Engraving and V-carving",
            ExampleKind::Laser => "Laser",
            ExampleKind::Rotary => "Rotary axis",
            ExampleKind::Other => "Other jobs",
        }
    }

    /// The kind of a job: a rotary setup first, then a laser operation, engraving or
    /// V-carving, a 3D operation; the rest is 2D milling.
    pub fn of(job: &Job) -> ExampleKind {
        let setups = &job.setups;
        if setups
            .iter()
            .any(|s| matches!(s.workholding, Workholding::Rotary { .. }))
        {
            return ExampleKind::Rotary;
        }
        let ops: Vec<&OpKind> = setups
            .iter()
            .flat_map(|s| s.operations.iter().map(|o| &o.kind))
            .collect();
        let has = |f: fn(&OpKind) -> bool| ops.iter().any(|k| f(k));
        if has(|k| matches!(k, OpKind::LaserLine(_) | OpKind::LaserFill(_))) {
            ExampleKind::Laser
        } else if has(|k| matches!(k, OpKind::RotaryRough(_) | OpKind::RotaryFinish(_))) {
            ExampleKind::Rotary
        } else if has(|k| matches!(k, OpKind::Engrave(_) | OpKind::Vcarve(_))) {
            ExampleKind::Engraving
        } else if has(|k| {
            matches!(
                k,
                OpKind::Dropcutter(_) | OpKind::Waterline(_) | OpKind::Zlevel(_)
            )
        }) {
            ExampleKind::Surfaces3d
        } else {
            ExampleKind::Milling2d
        }
    }
}

/// One example: a job and what it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ExampleJob {
    /// Its directory's name (`07-pocket-rect`).
    pub name: String,
    /// The path of its job file: `builtin:examples/<name>/job.json`, or an absolute path.
    pub job: String,
    /// What it shows (the job's `meta.notes`).
    pub notes: String,
    /// Its group on the start screen.
    pub kind: ExampleKind,
    /// The single-line fonts its engraved text names that are not built into PathCraft (by file
    /// stem, in name order): these come from `PATHCRAFT_FONTS_DIR` (D153).
    pub fonts: Vec<String>,
}

impl ExampleJob {
    fn new(name: String, job: String, bytes: Option<&[u8]>) -> ExampleJob {
        let notes = bytes.map(notes_of).unwrap_or_default();
        let parsed = bytes.and_then(|b| serde_json::from_slice::<Job>(b).ok());
        let (kind, fonts) = match &parsed {
            Some(j) => (ExampleKind::of(j), fonts_of(j)),
            None => (ExampleKind::Other, Vec::new()),
        };
        ExampleJob {
            name,
            job,
            notes,
            kind,
            fonts,
        }
    }
}

/// The fonts a job's engraved text names that are not built in, in name order without repeats.
fn fonts_of(job: &Job) -> Vec<String> {
    let mut fonts: Vec<String> = job
        .setups
        .iter()
        .flat_map(|s| &s.operations)
        .filter_map(|o| o.geometry.text.as_ref().map(|t| t.font.clone()))
        .filter(|f| pathcraft_engine::bundled_fonts::font(f).is_none())
        .collect();
    fonts.sort();
    fonts.dedup();
    fonts
}

fn notes_of(job: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(job)
        .ok()
        .and_then(|v| v["meta"]["notes"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The built-in examples, in name order.
pub fn builtin_examples() -> Vec<ExampleJob> {
    data::EXAMPLES
        .iter()
        .filter_map(|(name, files)| {
            let job = files.iter().find(|(f, _)| *f == "job.json")?.1;
            let bytes = inflate(&format!("examples/{name}/job.json"), job).ok();
            Some(ExampleJob::new(
                (*name).to_owned(),
                format!("{BUILTIN}examples/{name}/job.json"),
                bytes.as_deref(),
            ))
        })
        .collect()
}

/// The examples: every directory of `given` (`$PATHCRAFT_EXAMPLES`) that holds a `job.json`,
/// in name order, at most [`MAX_EXAMPLES`]; without `given`, the built-in ones. With none, why.
pub fn examples(given: Option<String>) -> (Vec<ExampleJob>, Option<String>) {
    let Some(given) = given.filter(|g| !g.is_empty()) else {
        return (builtin_examples(), None);
    };
    let none = |why: String| {
        (
            Vec::new(),
            Some(format!(
                "No examples: {why}. Set PATHCRAFT_EXAMPLES to a directory of job directories, \
                 or unset it for the built-in examples."
            )),
        )
    };
    let dir = match std::fs::canonicalize(&given) {
        Ok(d) => d,
        Err(e) => return none(format!("PATHCRAFT_EXAMPLES {given}: {e}")),
    };
    let mut jobs: Vec<(String, PathBuf)> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let job = e.path().join("job.json");
                let name = e.file_name().into_string().ok()?;
                job.is_file().then_some((name, job))
            })
            .collect(),
        Err(e) => return none(format!("{}: {e}", dir.display())),
    };
    jobs.sort();
    jobs.truncate(MAX_EXAMPLES);
    let list: Vec<ExampleJob> = jobs
        .into_iter()
        .filter_map(|(name, job)| {
            let path = job.to_str()?.to_owned();
            let bytes = read_capped(&job).ok();
            Some(ExampleJob::new(name, path, bytes.as_deref()))
        })
        .collect();
    if list.is_empty() {
        return none(format!("{} holds no job.json", dir.display()));
    }
    (list, None)
}

#[cfg(test)]
mod tests;
