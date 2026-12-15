//! The user's tool libraries as a set (D119, architecture §9.1): which of the files of the
//! configuration directory's `tool-libraries/` are libraries and what each is called, and what
//! a job's linked tools become when they are refreshed from them (`tools.sync`).
//!
//! Nothing here reads a file: a front end hands in each file's bytes ([`assemble`]), so the
//! desktop app, the CLI and the MCP server decide with one implementation, and the engine stays
//! free of the file system (wasm).
//!
//! A library is known by its `name`, the value a job tool's `library` and a job's `libraries`
//! hold; a file without one is called by its file name without the extension. Names are unique
//! among the libraries loaded: of two files with one name the first by file name is used, and
//! a notice names both. A file that is no valid library is a notice and is left alone. Before
//! the desktop app has copied it into the folder ([`LEGACY_MARKER`]), the `tools.json` beside
//! the folder is a library too, called [`LEGACY_NAME`] unless it has a name ([`legacy`],
//! [`with_legacy`]). Names are compared as written: `Shop` and `shop` are two libraries.
//!
//! A job tool is linked to the library tool whose library its `library` names and whose id is
//! its `library_id`, or its own `id` without one. A refresh ([`plan`]) gives it the library
//! tool's data and presets; its T number, its id and the link itself stay the job's.

use pathcraft_job::FeedPreset;
use pathcraft_job::Job;
use pathcraft_job::MAX_LIBRARY_BYTES;
use pathcraft_job::MAX_NAME_CHARS;
use pathcraft_job::ToolEntry;
use pathcraft_job::ToolLibrary;
use serde_json::Value;
use std::collections::BTreeMap;

/// The folder of the libraries in the configuration directory.
pub const LIBRARY_DIR: &str = "tool-libraries";

/// The one library file of installations older than [`LIBRARY_DIR`], beside it.
pub const LEGACY_FILE: &str = "tools.json";

/// What the library of [`LEGACY_FILE`] is called when it has no name.
pub const LEGACY_NAME: &str = "My tools";

/// The note the desktop app leaves beside [`LEGACY_FILE`] once it has copied it into
/// [`LIBRARY_DIR`]: while there is a [`LEGACY_FILE`] and no note, the copy is still to be
/// made (the app makes it, or says at every start why it could not), and the CLI and MCP
/// server read the old file where it is.
pub const LEGACY_MARKER: &str = "tools.json.copied";

/// What [`LEGACY_MARKER`] holds, for a person who finds it.
pub const LEGACY_MARKER_TEXT: &str =
    "PathCraft copied tools.json into tool-libraries/ and does not read it any more.\n";

/// The most library files read from the folder (as many as a job lists libraries).
pub const MAX_LIBRARY_FILES: usize = pathcraft_job::MAX_JOB_LIBRARIES;

/// The most problems of one file a notice spells out.
const MAX_PROBLEMS_SHOWN: usize = 3;

/// A file of the folder as the front end read it: what it is shown as (its path) and its
/// bytes, or why it could not be read.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryFile {
    pub source: String,
    pub bytes: Result<Vec<u8>, String>,
}

/// A library in use: its name, the file it came from and its checked contents (whose `name`
/// is the name it goes by).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedLibrary {
    pub name: String,
    pub source: String,
    pub library: ToolLibrary,
}

/// The libraries in use, in the order of their file names, and what to tell the user about
/// the files that are not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibrarySet {
    pub libraries: Vec<LoadedLibrary>,
    pub notices: Vec<String>,
}

/// The file name of `source` without its directories and its `.json`.
fn stem(source: &str) -> &str {
    let file = source.rsplit(['/', '\\']).next().unwrap_or(source);
    match file.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("json") => stem,
        _ => file,
    }
}

/// Why `name` cannot be a library's name (the rule of the file format's `name`).
fn name_problem(name: &str) -> Option<String> {
    let chars = name.chars().count();
    if name.trim().is_empty() {
        Some("it is empty".to_owned())
    } else if name.trim() != name {
        Some("it starts or ends with a space".to_owned())
    } else if chars > MAX_NAME_CHARS {
        Some(format!(
            "it has {chars} characters; a library name has at most {MAX_NAME_CHARS}"
        ))
    } else if name.chars().any(char::is_control) {
        Some("it holds a control character".to_owned())
    } else {
        None
    }
}

/// Reads and checks one library file; `default_name` names it when it has no `name`.
fn read(file: LibraryFile, default_name: &str) -> Result<LoadedLibrary, String> {
    let source = file.source;
    let bytes = file.bytes.map_err(|e| format!("{source}: {e}"))?;
    if bytes.len() > MAX_LIBRARY_BYTES {
        return Err(format!(
            "{source}: {} bytes; a tool library is limited to {MAX_LIBRARY_BYTES} bytes",
            bytes.len()
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{source}: it is not UTF-8 text"))?;
    let mut library = ToolLibrary::from_json(&text).map_err(|errs| {
        let mut shown: Vec<String> = errs
            .iter()
            .take(MAX_PROBLEMS_SHOWN)
            .map(ToString::to_string)
            .collect();
        if errs.len() > MAX_PROBLEMS_SHOWN {
            shown.push(format!("and {} more", errs.len() - MAX_PROBLEMS_SHOWN));
        }
        format!("{source}: it is no tool library: {}", shown.join("; "))
    })?;
    let name = match &library.name {
        Some(n) => n.clone(),
        None => {
            if let Some(why) = name_problem(default_name) {
                return Err(format!(
                    "{source}: the library has no `name`, and its file name gives none \
                     ({why}); give it a `name`"
                ));
            }
            default_name.to_owned()
        }
    };
    library.name = Some(name.clone());
    Ok(LoadedLibrary {
        name,
        source,
        library,
    })
}

/// The libraries among the files of the folder. A file that cannot be read, is no library or
/// carries the name of an earlier one is a notice and is not used; more than
/// [`MAX_LIBRARY_FILES`] files are a notice, and the first by name are read.
pub fn assemble(mut files: Vec<LibraryFile>) -> LibrarySet {
    let mut set = LibrarySet::default();
    files.sort_by(|a, b| a.source.cmp(&b.source));
    if files.len() > MAX_LIBRARY_FILES {
        set.notices.push(format!(
            "{} tool library files; the first {MAX_LIBRARY_FILES} by name are read",
            files.len()
        ));
        files.truncate(MAX_LIBRARY_FILES);
    }
    for file in files {
        let default_name = stem(&file.source).to_owned();
        match read(file, &default_name) {
            Ok(lib) => match set.libraries.iter().find(|l| l.name == lib.name) {
                Some(first) => set.notices.push(format!(
                    "{}: the tool library is not used: its name `{}` is also that of {}, \
                     which is used; rename one of them",
                    lib.source, lib.name, first.source
                )),
                None => set.libraries.push(lib),
            },
            Err(why) => set
                .notices
                .push(format!("{why}; the file is left as it is and not used")),
        }
    }
    set
}

/// The library of a [`LEGACY_FILE`]: called [`LEGACY_NAME`] unless it has a name.
pub fn legacy(file: LibraryFile) -> Result<LoadedLibrary, String> {
    read(file, LEGACY_NAME)
}

/// `set` with the library of a [`LEGACY_FILE`] that has not been copied into the folder yet:
/// under its name, or `<name> (tools.json)` (then `… 2`, `… 3`) while a library of the folder
/// has it. A folder library with its name and contents is the copy already, and nothing is
/// added.
pub fn with_legacy(mut set: LibrarySet, mut legacy: LoadedLibrary) -> LibrarySet {
    if set
        .libraries
        .iter()
        .any(|l| l.name == legacy.name && l.library == legacy.library)
    {
        return set;
    }
    let taken = |n: &str| set.libraries.iter().any(|l| l.name == n);
    match legacy_name(&legacy.name, &taken) {
        Some(n) => {
            legacy.library.name = Some(n.clone());
            legacy.name = n;
        }
        None => {
            set.notices.push(format!(
                "{}: the tool library is not used: its name `{}` is taken, and no other is \
                 free; give it a `name`",
                legacy.source, legacy.name
            ));
            return set;
        }
    }
    set.libraries.push(legacy);
    set
}

/// The name the library of a [`LEGACY_FILE`] called `name` goes by beside libraries whose
/// names are `taken`: `name`, or `<name> (tools.json)`, then `… 2`, `… 3`. `None` when none
/// of them is free or a name.
pub fn legacy_name(name: &str, taken: &dyn Fn(&str) -> bool) -> Option<String> {
    if !taken(name) {
        return Some(name.to_owned());
    }
    let base = format!("{name} ({LEGACY_FILE})");
    std::iter::once(base.clone())
        .chain((2..=MAX_LIBRARY_FILES.saturating_add(2)).map(|n| format!("{base} {n}")))
        .find(|n| !taken(n))
        .filter(|n| name_problem(n).is_none())
}

/// File names Windows keeps for its devices, whatever their extension.
fn reserved(stem: &str) -> bool {
    matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()))
}

/// A file name (without `.json`) for a library called `name` that `taken` does not hold yet:
/// its letters and digits in lower case with `-` between them (`My tools` → `my-tools`), then
/// `-2`, `-3`, … while taken or a name Windows keeps for a device (`con`, `aux`, `com1`).
/// `None` when no such name is free.
pub fn file_stem(name: &str, taken: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut slug = String::new();
    for c in name.chars().take(MAX_NAME_CHARS) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let base = if slug.is_empty() { "library" } else { slug };
    // A name Windows keeps for a device is never a file's.
    let taken = |s: &str| reserved(s) || taken(s);
    if !taken(base) {
        return Some(base.to_owned());
    }
    (2..=MAX_LIBRARY_FILES.saturating_add(1))
        .map(|n| format!("{base}-{n}"))
        .find(|s| !taken(s))
}

/// One value of a job tool that a refresh changes.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldChange {
    /// A JSON pointer into the job tool (`/tool/flute_length`, `/presets/1/cut`, `/presets`).
    pub pointer: String,
    /// The change in words: `flute_length 20 → 22`.
    pub text: String,
}

/// A job tool whose library tool differs from it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolChange {
    /// The tool's index in the job's `tools`.
    pub index: usize,
    /// The library it is linked to.
    pub library: String,
    /// The library tool's id.
    pub library_id: String,
    /// The job tool refreshed.
    pub entry: ToolEntry,
    pub fields: Vec<FieldChange>,
}

/// A linked job tool whose library has no tool of its id.
#[derive(Debug, Clone, PartialEq)]
pub struct MissingTool {
    pub index: usize,
    pub tool: String,
    pub library: String,
    pub library_id: String,
}

/// What refreshing a job's linked tools from `libraries` would do.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncPlan {
    /// The tools that differ from their library tool, in the job's order.
    pub changes: Vec<ToolChange>,
    /// The libraries job tools name that are not among those given, each with the ids of its
    /// job tools, in the order of the names.
    pub missing_libraries: BTreeMap<String, Vec<String>>,
    pub missing_tools: Vec<MissingTool>,
}

/// A value as a message shows it: text without quotes, `none` when absent.
fn shown(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "none".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

/// The leaves at which `old` and `new` differ, under `pointer` (a JSON pointer) and `label`
/// (the dotted path a message shows). Arrays of different lengths differ as a whole.
fn diff(
    old: Option<&Value>,
    new: Option<&Value>,
    pointer: &str,
    label: &str,
    out: &mut Vec<FieldChange>,
) {
    if old == new {
        return;
    }
    match (old, new) {
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for k in keys {
                let label = if label.is_empty() {
                    k.clone()
                } else {
                    format!("{label}.{k}")
                };
                diff(a.get(k), b.get(k), &format!("{pointer}/{k}"), &label, out);
            }
        }
        (Some(Value::Array(a)), Some(Value::Array(b))) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(
                    Some(x),
                    Some(y),
                    &format!("{pointer}/{i}"),
                    &format!("{label}[{i}]"),
                    out,
                );
            }
        }
        _ => out.push(FieldChange {
            pointer: pointer.to_owned(),
            text: format!("{label} {} → {}", shown(old), shown(new)),
        }),
    }
}

fn value<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// What a message calls a preset: its material, `default` for the one without.
fn preset_name(p: &FeedPreset) -> String {
    match &p.material {
        None => "default".to_owned(),
        Some(m) => match value(m) {
            // `{ "wood": { "kind": "oak" } }`, `{ "wood": {} }`, `{ "other": "brass" }`.
            Value::Object(o) => match o.iter().next() {
                Some((_, Value::String(s))) => s.clone(),
                Some((k, inner)) => match inner.get("kind").and_then(Value::as_str) {
                    Some(kind) => format!("{k} ({kind})"),
                    None => k.clone(),
                },
                None => "default".to_owned(),
            },
            v => shown(Some(&v)),
        },
    }
}

/// The changes between a job tool's presets and its library tool's, by material: a preset
/// added, removed or with other values; the same presets in another order are one change.
fn diff_presets(old: &[FeedPreset], new: &[FeedPreset], out: &mut Vec<FieldChange>) {
    if old == new {
        return;
    }
    let before = out.len();
    // A changed value is located where the refreshed job has it: in the library's order.
    for (i, n) in new.iter().enumerate() {
        match old.iter().find(|o| o.material == n.material) {
            None => out.push(FieldChange {
                pointer: "/presets".to_owned(),
                text: format!("the preset for {} added", preset_name(n)),
            }),
            Some(o) => {
                let mut ov = value(o);
                let mut nv = value(n);
                for v in [&mut ov, &mut nv] {
                    if let Some(m) = v.as_object_mut() {
                        m.remove("material");
                    }
                }
                diff(
                    Some(&ov),
                    Some(&nv),
                    &format!("/presets/{i}"),
                    &format!("presets[{}]", preset_name(n)),
                    out,
                );
            }
        }
    }
    for o in old {
        if !new.iter().any(|n| n.material == o.material) {
            out.push(FieldChange {
                pointer: "/presets".to_owned(),
                text: format!("the preset for {} removed", preset_name(o)),
            });
        }
    }
    if out.len() == before {
        out.push(FieldChange {
            pointer: "/presets".to_owned(),
            text: "the order of the presets".to_owned(),
        });
    }
}

/// What a refresh of `job`'s linked tools from `libraries` changes, and which links lead
/// nowhere. The job is not changed.
pub fn plan(job: &Job, libraries: &[LoadedLibrary]) -> SyncPlan {
    let mut plan = SyncPlan::default();
    for (index, entry) in job.tools.iter().enumerate() {
        let Some(name) = &entry.library else {
            continue;
        };
        let Some(lib) = libraries.iter().find(|l| &l.name == name) else {
            plan.missing_libraries
                .entry(name.clone())
                .or_default()
                .push(entry.id.clone());
            continue;
        };
        let library_id = entry.library_id.as_ref().unwrap_or(&entry.id);
        let Some(tool) = lib.library.tools.iter().find(|t| &t.id == library_id) else {
            plan.missing_tools.push(MissingTool {
                index,
                tool: entry.id.clone(),
                library: name.clone(),
                library_id: library_id.clone(),
            });
            continue;
        };
        let fresh = ToolEntry {
            tool: tool.tool.in_job(entry.tool.number),
            presets: tool.presets.clone(),
            ..entry.clone()
        };
        if fresh == *entry {
            continue;
        }
        let mut fields = Vec::new();
        diff(
            Some(&value(&entry.tool)),
            Some(&value(&fresh.tool)),
            "/tool",
            "",
            &mut fields,
        );
        diff_presets(&entry.presets, &fresh.presets, &mut fields);
        plan.changes.push(ToolChange {
            index,
            library: name.clone(),
            library_id: library_id.clone(),
            entry: fresh,
            fields,
        });
    }
    plan
}

#[cfg(test)]
#[path = "libraries_tests.rs"]
mod tests;
