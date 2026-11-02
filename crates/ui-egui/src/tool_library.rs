//! The user's tool library (M2b.25, D58; architecture §9.1): the tools kept from job to job,
//! in the front end's settings store ([`crate::files::Settings`], the desktop app's
//! configuration directory) as `tools.json`, a `pathcraft.tools/1` file.
//!
//! The library logic lives here, apart from the inspector that shows it from the job tree
//! (M2b.17, `editors::library_ui`): what a library tool becomes in a job
//! ([`entry_for_job`]), what a job tool does to the library when it is saved back
//! ([`with_tool_saved`], [`with_preset_saved`]), and the shell's actions over them. The file is
//! read and checked by the engine (`tools.load`, which also hands out the demo tools of a fresh
//! installation) and checked again before every store (`tools.check`), so every front end reads
//! it with the one parser; adding a tool to the job is `job.edit`.
//!
//! What can go wrong is reported, never a panic: a stored library that is not one (not text,
//! larger than [`MAX_LIBRARY_BYTES`], not JSON, another schema, a bad tool) is a start-up
//! notice in the Messages tab and the library starts empty; the unreadable file stays where it
//! is until a tool is next saved to the library, which first keeps it as
//! [`UNREADABLE_NAME`]. A store that cannot be written is an error of the action
//! (`library_not_saved`), and the library stays as it was.

use crate::Shell;
use crate::messages::Scope;
use crate::messages::code;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

/// The settings name of the library.
pub const LIBRARY_NAME: &str = "tools.json";

/// Where an unreadable library is kept before a new one replaces it.
pub const UNREADABLE_NAME: &str = "tools-unreadable.json";

/// The library's schema id.
pub const TOOLS_SCHEMA: &str = "pathcraft.tools/1";

/// The largest library read; a larger file is refused unread (`pathcraft_job`'s limit, which
/// a test keeps equal).
pub const MAX_LIBRARY_BYTES: usize = 1024 * 1024;

/// What every demo tool and preset says about itself.
pub const DEMO_NOTE: &str = "demo values: check against your tool maker's figures";

/// Where the library shown came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    /// Not loaded yet (before the first frame).
    #[default]
    NotLoaded,
    /// Nothing stored yet: the demo tools of a fresh installation (`tools.load` without a
    /// library). They are stored with the first change.
    Demo,
    /// Read from the settings store.
    Stored,
    /// The stored library could not be read: the library starts empty and the file is kept
    /// as [`UNREADABLE_NAME`] when a tool is next saved.
    Unreadable,
}

/// The library as the shell shows it: its tools as `tools.load` and `tools.check` hand them
/// out (`{ id, tool, presets, demo, notes }`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolLibrary {
    pub tools: Vec<Value>,
    pub origin: Origin,
}

impl ToolLibrary {
    pub fn tool(&self, id: &str) -> Option<&Value> {
        self.tools.iter().find(|t| t["id"] == id)
    }
}

/// Whether a library tool or a preset is demo data.
pub fn is_demo(v: &Value) -> bool {
    v["demo"] == json!(true)
}

/// The tool `tool` of the library as a new entry of `job`'s tool list: its id, or the first of
/// `<id>-2`, `<id>-3`, … the job does not use; its T number, or the next one after the job's
/// highest when the job uses it already; its presets with their demo marks. The library's
/// notes and the tool's own demo mark stay in the library.
pub fn entry_for_job(job: &Value, tool: &Value) -> Value {
    let tools = job["tools"].as_array().map_or(&[][..], Vec::as_slice);
    let ids: BTreeSet<&str> = tools.iter().filter_map(|t| t["id"].as_str()).collect();
    let numbers: BTreeSet<u64> = tools
        .iter()
        .filter_map(|t| t["tool"]["number"].as_u64())
        .collect();
    let base = tool["id"].as_str().unwrap_or("tool");
    let id = if ids.contains(base) {
        // An id has at most 64 characters (job format): room for the suffix.
        let stem: String = base.chars().take(56).collect();
        (2..=ids.len().saturating_add(2))
            .map(|n| format!("{stem}-{n}"))
            .find(|c| !ids.contains(c.as_str()))
            .unwrap_or(stem)
    } else {
        base.to_owned()
    };
    let mut physical = tool["tool"].clone();
    let number = physical["number"].as_u64().unwrap_or(0);
    if number == 0 || numbers.contains(&number) {
        let next = numbers.last().map_or(1, |n| n.saturating_add(1));
        physical["number"] = json!(next);
    }
    let mut entry = json!({ "id": id, "tool": physical });
    if let Some(p) = tool["presets"].as_array().filter(|p| !p.is_empty()) {
        entry["presets"] = Value::Array(p.clone());
    }
    entry
}

/// A preset's numbers and material, without its demo mark.
fn preset_values(p: &Value) -> Value {
    let mut p = p.clone();
    if let Some(m) = p.as_object_mut() {
        m.remove("demo");
    }
    p
}

/// A job tool `new` as the user applies it over `old`: a preset whose numbers or material
/// changed is the user's now and loses its demo mark; one left as it was keeps it.
pub fn presets_changed_lose_demo(old: &Value, new: &Value) -> Value {
    let mut out = new.clone();
    let olds = old["presets"].as_array().map_or(&[][..], Vec::as_slice);
    // `get_mut`, not indexing, which would add `"presets": null` to a tool without any.
    if let Some(presets) = out.get_mut("presets").and_then(Value::as_array_mut) {
        for (i, p) in presets.iter_mut().enumerate() {
            let same = olds
                .get(i)
                .is_some_and(|o| preset_values(o) == preset_values(p));
            if !same && let Some(m) = p.as_object_mut() {
                m.remove("demo");
            }
        }
    }
    out
}

/// The library tool a job's tool `entry` becomes: its id, tool and presets, the user's (no
/// demo mark of its own), keeping the notes of a library tool of the user's it replaces.
fn from_entry(entry: &Value, replaced: Option<&Value>) -> Value {
    let mut t = json!({ "id": entry["id"], "tool": entry["tool"] });
    if let Some(p) = entry["presets"].as_array().filter(|p| !p.is_empty()) {
        t["presets"] = Value::Array(p.clone());
    }
    if let Some(r) = replaced.filter(|r| !is_demo(r))
        && let Some(n) = r["notes"].as_str().filter(|n| !n.is_empty())
    {
        t["notes"] = json!(n);
    }
    t
}

/// `tools` with the job's tool `entry` saved: in place of the library tool with its id, or
/// added at the end. `None` when the library holds it already as it is.
pub fn with_tool_saved(tools: &[Value], entry: &Value) -> Option<Vec<Value>> {
    let mut out = tools.to_vec();
    match out.iter().position(|t| t["id"] == entry["id"]) {
        Some(i) => {
            let old = out.get(i)?;
            let same = old["tool"] == entry["tool"]
                && old["presets"].as_array().map_or(&[][..], Vec::as_slice)
                    == entry["presets"].as_array().map_or(&[][..], Vec::as_slice);
            if same {
                return None;
            }
            let new = from_entry(entry, Some(old));
            if let Some(slot) = out.get_mut(i) {
                *slot = new;
            }
        }
        None => out.push(from_entry(entry, None)),
    }
    Some(out)
}

/// `tools` with the job tool `entry`'s preset for `material` saved as the library tool's
/// preset for it (replacing the one it has), or, when the library has no tool with the
/// entry's id, the tool added with that preset alone. `Err` says why there is nothing to save.
pub fn with_preset_saved(
    tools: &[Value],
    entry: &Value,
    material: &Value,
) -> Result<Option<Vec<Value>>, String> {
    let preset = entry["presets"]
        .as_array()
        .and_then(|p| p.iter().find(|p| p["material"] == *material))
        .ok_or_else(|| {
            format!(
                "tool {} has no preset for {}",
                entry["id"].as_str().unwrap_or_default(),
                crate::editors::material_text(material)
            )
        })?;
    let mut out = tools.to_vec();
    match out.iter_mut().find(|t| t["id"] == entry["id"]) {
        Some(t) => {
            let list = t["presets"].as_array().cloned().unwrap_or_default();
            if list.iter().any(|p| p == preset) {
                return Ok(None);
            }
            let mut list: Vec<Value> = list
                .into_iter()
                .filter(|p| p["material"] != *material)
                .collect();
            list.push(preset.clone());
            t["presets"] = Value::Array(list);
        }
        None => {
            let mut only = entry.clone();
            only["presets"] = json!([preset]);
            out.push(from_entry(&only, None));
        }
    }
    Ok(Some(out))
}

/// The scope of the library's actions in the Messages tab ("tool library").
fn scope() -> Scope {
    Scope::Edit("tool-library".to_owned())
}

impl Shell {
    /// The tool library as shown.
    pub fn tool_library(&self) -> &ToolLibrary {
        &self.library
    }

    /// Reads the library on the first frame: the stored one (`tools.load` with its text), or,
    /// with none stored yet or no settings store, the demo tools (`tools.load` without one).
    /// A library that cannot be read is a start-up notice and the library starts empty.
    pub(crate) fn load_tool_library(&mut self) {
        let stored = match &self.files.settings {
            None => Ok(None),
            Some(s) => s.load(LIBRARY_NAME),
        };
        let unreadable = |why: String| {
            format!(
                "the tool library ({LIBRARY_NAME}) cannot be read: {why}; the library starts \
                 empty, and the file is kept as {UNREADABLE_NAME} when a tool is next saved to \
                 the library"
            )
        };
        let text = match stored {
            Ok(None) => None,
            Ok(Some(bytes)) if bytes.len() > MAX_LIBRARY_BYTES => {
                self.library.origin = Origin::Unreadable;
                self.notice(unreadable(format!(
                    "it is larger than {MAX_LIBRARY_BYTES} bytes ({} bytes)",
                    bytes.len()
                )));
                return;
            }
            Ok(Some(bytes)) => match String::from_utf8(bytes) {
                Ok(t) => Some(t),
                Err(_) => {
                    self.library.origin = Origin::Unreadable;
                    self.notice(unreadable("it is not text".to_owned()));
                    return;
                }
            },
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                self.notice(unreadable(e));
                return;
            }
        };
        let params = match &text {
            Some(t) => json!({ "text": t, "name": LIBRARY_NAME }),
            None => json!({}),
        };
        match self.call("tools.load", params) {
            Ok(v) => {
                self.library.tools = v["value"]["library"]["tools"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                self.library.origin = if text.is_some() {
                    Origin::Stored
                } else {
                    Origin::Demo
                };
            }
            Err(e) => {
                self.library.origin = Origin::Unreadable;
                let mut why = e.message.clone();
                for d in e.diagnostics.iter().take(5) {
                    let at = d
                        .location
                        .as_ref()
                        .map(crate::workspace::location_text)
                        .unwrap_or_default();
                    why.push_str(&format!("; {}: {} ({at})", d.code, d.message));
                }
                self.notice(unreadable(why));
            }
        }
    }

    /// Whether the library can be kept: `Err` says why not (no settings store).
    pub(crate) fn library_kept(&self) -> Result<(), &'static str> {
        if self.files.settings.is_some() {
            Ok(())
        } else {
            Err(
                "No settings store here (no configuration directory): the tool library \
                 cannot be kept",
            )
        }
    }

    /// *Add to job*: the library tool `id` copied into the job's tool list (`job.edit`), so
    /// the job stays complete on its own; the copy is selected in the job tree.
    pub(crate) fn add_library_tool(&mut self, id: &str) {
        let (Some(tool), Some(j)) = (self.library.tool(id).cloned(), &self.ws.job) else {
            return;
        };
        let entry = entry_for_job(&j.job, &tool);
        let new_id = entry["id"].as_str().unwrap_or_default().to_owned();
        self.begin(scope());
        let summary = if new_id == id {
            format!("add tool {id} from the tool library")
        } else {
            format!("add tool {id} from the tool library as {new_id}")
        };
        if self
            .edit(
                "job.edit",
                json!({
                    "patch": [{ "op": "add", "path": "/tools/-", "value": entry }],
                    "summary": summary,
                }),
            )
            .is_some()
        {
            self.select(crate::workspace::Selection::Tool(new_id));
        }
    }

    /// The job tool `id` as the job holds it.
    fn job_tool(&self, id: &str) -> Option<Value> {
        let j = self.ws.job.as_ref()?;
        j.job["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
    }

    /// *Save to library*: the job tool `id`, as applied in the job, saved to the library in
    /// place of the library tool with its id, or added.
    pub(crate) fn save_tool_to_library(&mut self, id: &str) {
        let Some(entry) = self.job_tool(id) else {
            return;
        };
        self.begin(scope());
        match with_tool_saved(&self.library.tools, &entry) {
            None => self.nothing_to_save(format!("the library holds tool {id} as it is")),
            Some(tools) => {
                self.store_library(tools, format!("tool {id} saved to the tool library"));
            }
        }
    }

    /// *Save as preset for <material>*: the job tool `id`'s preset for `material` saved as
    /// the library tool's preset for it.
    pub(crate) fn save_preset_to_library(&mut self, id: &str, material: &Value) {
        let Some(entry) = self.job_tool(id) else {
            return;
        };
        self.begin(scope());
        let what = crate::editors::material_text(material);
        match with_preset_saved(&self.library.tools, &entry, material) {
            Err(why) => self.nothing_to_save(why),
            Ok(None) => self.nothing_to_save(format!(
                "the library holds tool {id}'s preset for {what} as it is"
            )),
            Ok(Some(tools)) => {
                self.store_library(
                    tools,
                    format!("tool {id}'s preset for {what} saved to the tool library"),
                );
            }
        }
    }

    /// *Remove from library*: the library tool `id` removed (jobs keep their copies).
    pub(crate) fn remove_from_library(&mut self, id: &str) {
        self.begin(scope());
        let tools: Vec<Value> = self
            .library
            .tools
            .iter()
            .filter(|t| t["id"] != id)
            .cloned()
            .collect();
        if self.store_library(tools, format!("tool {id} removed from the tool library")) {
            self.select(crate::workspace::Selection::Library);
        }
    }

    fn nothing_to_save(&mut self, why: String) {
        self.msgs.push(
            Severity::Info,
            code::NOTHING_CHANGED,
            format!("Nothing to save: {why}"),
            None,
            None,
        );
    }

    /// Checks `tools` as a library (`tools.check`) and stores it; the library shown changes
    /// only when it is stored. An unreadable library is kept as [`UNREADABLE_NAME`] first.
    fn store_library(&mut self, tools: Vec<Value>, done: String) -> bool {
        if let Err(why) = self.library_kept() {
            self.msgs
                .push(Severity::Error, code::LIBRARY_NOT_SAVED, why, None, None);
            return false;
        }
        let library = json!({ "schema": TOOLS_SCHEMA, "tools": tools });
        let Some(v) = self.act("tools.check", json!({ "library": library })) else {
            return false;
        };
        let text = v["value"]["text"].as_str().unwrap_or_default().to_owned();
        let Some(settings) = self.files.settings.as_mut() else {
            return false;
        };
        let mut kept = None;
        if self.library.origin == Origin::Unreadable {
            let backup = match settings.load(LIBRARY_NAME) {
                Ok(None) => Ok(()),
                Ok(Some(old)) => settings.store(UNREADABLE_NAME, &old).map(|()| {
                    kept = Some(format!(
                        "; the unreadable library was kept as {UNREADABLE_NAME}"
                    ));
                }),
                Err(e) => Err(e),
            };
            if let Err(e) = backup {
                self.msgs.push(
                    Severity::Error,
                    code::LIBRARY_NOT_SAVED,
                    format!(
                        "the tool library was not saved: the unreadable {LIBRARY_NAME} could \
                         not be kept as {UNREADABLE_NAME} first ({e})"
                    ),
                    None,
                    None,
                );
                return false;
            }
        }
        if let Err(e) = settings.store(LIBRARY_NAME, text.as_bytes()) {
            self.msgs.push(
                Severity::Error,
                code::LIBRARY_NOT_SAVED,
                format!("the tool library was not saved: {e}"),
                None,
                None,
            );
            return false;
        }
        self.library.tools = v["value"]["library"]["tools"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        self.library.origin = Origin::Stored;
        self.msgs.push(
            Severity::Info,
            code::LIBRARY_SAVED,
            format!("{done}{}", kept.unwrap_or_default()),
            None,
            None,
        );
        true
    }
}

#[cfg(test)]
mod tests;
