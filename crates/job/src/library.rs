//! The user's tool library, `pathcraft.tools/1` (architecture §3 and §9.1, D58).
//!
//! A small format of its own beside the job: the tools a user keeps from job to job, each the
//! job's tool entry (`id`, the physical `Tool`, feed presets per material) with a demo mark and
//! free-text notes. A tool added to a job is copied into the job's tool list
//! ([`LibraryTool::entry`]), so a job stays complete on its own; a job's tool is saved back with
//! [`LibraryTool::from_entry`]. The front end keeps the file (the desktop app in the user's
//! configuration directory); this crate only reads, checks and writes its text.
//!
//! T numbers need not be unique here: a T number is a slot of one machine's tool changer, which
//! the job assigns when the tool is copied into it.

use crate::DataError;
use crate::FeedPreset;
use crate::ToolEntry;
use crate::error::check_schema;
use crate::error::code;
use crate::error::ptr;
use crate::job::is_false;
use crate::validate::id_problem;
use crate::validate::tool_problems;
use pathcraft_tool::Tool;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeSet;

pub const TOOLS_SCHEMA: &str = "pathcraft.tools/1";

/// The largest library file read (a cap on input-sized work, AGENTS.md rule 3). A library of
/// [`MAX_LIBRARY_TOOLS`] tools with a few presets each is far below it.
pub const MAX_LIBRARY_BYTES: usize = 1024 * 1024;

/// The most tools a library holds.
pub const MAX_LIBRARY_TOOLS: usize = 1000;

/// The most feed presets one tool of the library holds.
pub const MAX_PRESETS: usize = 64;

/// A tool library: the tools a user keeps from job to job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolLibrary {
    /// Optional JSON Schema reference for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<String>,
    /// Always `pathcraft.tools/1`.
    pub schema: String,
    /// The tools, in the order the user keeps them; ids are unique.
    pub tools: Vec<LibraryTool>,
}

/// One tool of the library: a job's tool entry (`id`, `tool`, `presets`) with a demo mark and
/// notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryTool {
    /// Unique in the library; the tool keeps it in a job when no job tool has it yet.
    pub id: String,
    pub tool: Tool,
    /// Feeds and speeds per material. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<FeedPreset>,
    /// Demo data: a tool PathCraft ships for trying it out, not a product's data. Its
    /// dimensions are an example; measure your own tool. Default: false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub demo: bool,
    /// Free text: where the data come from, what the tool is for. Default: empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl LibraryTool {
    /// The tool as a job's tool entry: id, tool and presets (each keeps its demo mark). The
    /// library's notes and the tool's demo mark stay in the library.
    pub fn entry(&self) -> ToolEntry {
        ToolEntry {
            id: self.id.clone(),
            tool: self.tool.clone(),
            presets: self.presets.clone(),
        }
    }

    /// A job's tool entry as a library tool of the user's: not demo data, no notes.
    pub fn from_entry(entry: ToolEntry) -> LibraryTool {
        LibraryTool {
            id: entry.id,
            tool: entry.tool,
            presets: entry.presets,
            demo: false,
            notes: String::new(),
        }
    }
}

impl Default for ToolLibrary {
    /// An empty library.
    fn default() -> Self {
        ToolLibrary {
            json_schema: None,
            schema: TOOLS_SCHEMA.to_owned(),
            tools: Vec::new(),
        }
    }
}

impl ToolLibrary {
    /// Parses and checks a library file: every problem with its JSON pointer, or the line and
    /// column of a syntax error. A file larger than [`MAX_LIBRARY_BYTES`] is `too_large`
    /// before it is parsed.
    pub fn from_json(text: &str) -> Result<ToolLibrary, Vec<DataError>> {
        if text.len() > MAX_LIBRARY_BYTES {
            return Err(vec![DataError::at(
                code::TOO_LARGE,
                "",
                format!(
                    "{} bytes; a tool library is limited to {MAX_LIBRARY_BYTES} bytes",
                    text.len()
                ),
            )]);
        }
        check_schema(text, TOOLS_SCHEMA).map_err(|e| vec![e])?;
        let lib: ToolLibrary =
            serde_json::from_str(text).map_err(|e| vec![DataError::parse(&e)])?;
        let errs = lib.validate();
        if errs.is_empty() { Ok(lib) } else { Err(errs) }
    }

    /// Every problem of the library: its schema, the number of tools, ids (well formed and
    /// unique), each tool's data and its presets.
    pub fn validate(&self) -> Vec<DataError> {
        let mut errs = Vec::new();
        if self.schema != TOOLS_SCHEMA {
            errs.push(DataError::at(
                code::SCHEMA_VERSION,
                "/schema",
                format!("expected `{TOOLS_SCHEMA}`, found `{}`", self.schema),
            ));
        }
        if self.tools.len() > MAX_LIBRARY_TOOLS {
            errs.push(DataError::at(
                code::TOO_LARGE,
                "/tools",
                format!(
                    "{} tools; a library holds at most {MAX_LIBRARY_TOOLS}",
                    self.tools.len()
                ),
            ));
            return errs;
        }
        let mut ids = BTreeSet::new();
        for (i, t) in self.tools.iter().enumerate() {
            let at = ptr("/tools", i);
            errs.extend(id_problem(ptr(&at, "id"), &t.id, &mut ids, "tool"));
            if t.presets.len() > MAX_PRESETS {
                errs.push(DataError::at(
                    code::TOO_LARGE,
                    ptr(&at, "presets"),
                    format!(
                        "{} presets; a tool holds at most {MAX_PRESETS}",
                        t.presets.len()
                    ),
                ));
                continue;
            }
            errs.extend(tool_problems(&at, &t.tool, &t.presets));
        }
        errs
    }

    /// Pretty JSON with keys in struct order and a final newline (deterministic, §3).
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn tool(&self, id: &str) -> Option<&LibraryTool> {
        self.tools.iter().find(|t| t.id == id)
    }
}
