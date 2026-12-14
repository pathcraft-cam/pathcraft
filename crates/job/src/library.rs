//! The user's tool library, `pathcraft.tools/1` (architecture §3 and §9.1, D58).
//!
//! A small format of its own beside the job: the tools a user keeps from job to job, each the
//! job's tool entry (`id`, the physical tool, feed presets per material) with a demo mark and
//! free-text notes; a laser head likewise (`lasers`, in the tools' id space). A tool added to a job is copied into the job's tool list
//! ([`LibraryTool::entry`]), so a job stays complete on its own; a job's tool is saved back with
//! [`LibraryTool::from_entry`]. The front end keeps the file (the desktop app in the user's
//! configuration directory) and imports and exports copies of it; this crate only reads,
//! checks and writes its text.
//!
//! T numbers are optional here and need not be unique (M2d.7, the owner's UI review 3): a T
//! number is a slot of one machine's tool changer, which matters only for the tools a job uses.
//! A library tool's physical data is therefore a [`LibraryToolData`], the job's [`Tool`] with
//! an optional `number`; a copy into a job keeps the number where it is free there and gets the
//! next one otherwise ([`job_number`]). Making the number optional was an additive change of
//! `pathcraft.tools/1` (D27): every file valid before reads the same.

use crate::DataError;
use crate::FeedPreset;
use crate::LaserEntry;
use crate::ToolEntry;
use crate::error::check_schema;
use crate::error::code;
use crate::error::ptr;
use crate::job::is_false;
use crate::validate::id_problem;
use crate::validate::laser_problem;
use crate::validate::name_problem;
use crate::validate::tool_problems;
use pathcraft_tool::Cutter;
use pathcraft_tool::HolderSection;
use pathcraft_tool::Laser;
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
    /// The library's name, as the user sees it and a job's `libraries` and a job tool's
    /// `library` name it (D119). Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The tools, in the order the user keeps them; ids are unique.
    pub tools: Vec<LibraryTool>,
    /// The laser heads, in the order the user keeps them; ids are unique among tools and
    /// lasers. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lasers: Vec<LibraryLaser>,
}

/// One laser of the library: a job's laser entry (`id`, `laser`) with a demo mark and notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryLaser {
    /// Unique in the library; the laser keeps it in a job when no job tool or laser has it yet.
    pub id: String,
    pub laser: Laser,
    /// Demo data: a laser PathCraft ships for trying it out, not a product's data. Default:
    /// false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub demo: bool,
    /// Free text: where the data come from, what the laser is for. Default: empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl LibraryLaser {
    /// The laser as a job's laser entry. The library's notes and demo mark stay in the library.
    pub fn entry(&self) -> LaserEntry {
        LaserEntry {
            id: self.id.clone(),
            laser: self.laser.clone(),
        }
    }

    /// A job's laser entry as a library laser of the user's: not demo data, no notes.
    pub fn from_entry(entry: LaserEntry) -> LibraryLaser {
        LibraryLaser {
            id: entry.id,
            laser: entry.laser,
            demo: false,
            notes: String::new(),
        }
    }
}

/// One tool of the library: a job's tool entry (`id`, `tool`, `presets`) with a demo mark and
/// notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryTool {
    /// Unique in the library; the tool keeps it in a job when no job tool has it yet.
    pub id: String,
    pub tool: LibraryToolData,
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
    /// The user's folder for the tool under its kind (D119), such as "roughing". Default: none,
    /// the kind itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A tool's physical data, as a job's tool has it (architecture §3, "Tool"), but its T number
/// is optional: only the tools a job uses need one.
//
// `in_job` and `from_tool` convert; they name every field, so a field added to the job's tool
// fails to build until it is added here too. The schema keeps the name `Tool`, so the file's
// published schema shows the change as what it is: `number` no longer required.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Tool")]
pub struct LibraryToolData {
    /// The T word the tool usually has, if any: a job keeps it when no other job tool has it,
    /// and gives the tool the next free one otherwise. It need not be unique in the library.
    /// Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    pub name: String,
    /// Cutting shape: the end mills `flat`, `ball` and `bull`, the cone kinds `vbit`, `chamfer`
    /// and `engraver` (angles are included angles).
    pub cutter: Cutter,
    /// Measured cutting diameter (mm); replaces the nominal one everywhere when set.
    /// Default: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_d: Option<f64>,
    /// Length of the cutting flutes (mm).
    pub flute_length: f64,
    /// Shank diameter (mm).
    pub shank_d: f64,
    /// Length from the holder face to the tip (mm).
    pub stickout: f64,
    /// Length from the spindle nose to the tip (mm).
    pub gauge_length: f64,
    /// Number of flutes.
    pub flutes: u32,
    /// Whether the tool cuts at its centre (can plunge).
    pub center_cutting: bool,
    /// Steepest ramp into material, degrees from the plane normal to the tool axis.
    /// Default: 90 for centre-cutting tools, 0 otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ramp_angle: Option<f64>,
    /// Holder sections from the tip upwards, starting at or above `stickout`. Default: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holder: Vec<HolderSection>,
}

impl LibraryToolData {
    /// The tool as a job's tool with T number `number`.
    pub fn in_job(&self, number: u32) -> Tool {
        let LibraryToolData {
            number: _,
            name,
            cutter,
            measured_d,
            flute_length,
            shank_d,
            stickout,
            gauge_length,
            flutes,
            center_cutting,
            max_ramp_angle,
            holder,
        } = self.clone();
        Tool {
            number,
            name,
            cutter,
            measured_d,
            flute_length,
            shank_d,
            stickout,
            gauge_length,
            flutes,
            center_cutting,
            max_ramp_angle,
            holder,
        }
    }

    /// A job's tool as library data, keeping its T number.
    pub fn from_tool(tool: Tool) -> LibraryToolData {
        let Tool {
            number,
            name,
            cutter,
            measured_d,
            flute_length,
            shank_d,
            stickout,
            gauge_length,
            flutes,
            center_cutting,
            max_ramp_angle,
            holder,
        } = tool;
        LibraryToolData {
            number: Some(number),
            name,
            cutter,
            measured_d,
            flute_length,
            shank_d,
            stickout,
            gauge_length,
            flutes,
            center_cutting,
            max_ramp_angle,
            holder,
        }
    }
}

/// The T number a tool numbered `own` (a library tool's, if it has one) gets in a job whose
/// tools use `used`: its own when the job has no tool with it, else the next one after the
/// job's highest (the lowest free one when the highest is `u32::MAX`). T numbers start at 1.
pub fn job_number(own: Option<u32>, used: &BTreeSet<u32>) -> u32 {
    if let Some(n) = own.filter(|n| *n != 0 && !used.contains(n)) {
        return n;
    }
    let lowest_free = || (1..=u32::MAX).find(|n| !used.contains(n)).unwrap_or(1);
    match used.last() {
        None => 1,
        Some(n) => n.checked_add(1).unwrap_or_else(lowest_free),
    }
}

impl LibraryTool {
    /// The tool as a job's tool entry with T number `number` ([`job_number`]): id, tool and
    /// presets (each keeps its demo mark). The library's notes, group and the tool's demo mark
    /// stay in the library; the entry names no library (the caller, which knows the library's
    /// name and whether the id changes in the job, sets `library` and `library_id`).
    pub fn entry(&self, number: u32) -> ToolEntry {
        ToolEntry {
            id: self.id.clone(),
            tool: self.tool.in_job(number),
            presets: self.presets.clone(),
            library: None,
            library_id: None,
        }
    }

    /// A job's tool entry as a library tool of the user's: not demo data, no notes, no group;
    /// it keeps the job tool's T number (the entry's `library` stays with the job).
    pub fn from_entry(entry: ToolEntry) -> LibraryTool {
        LibraryTool {
            id: entry.id,
            tool: LibraryToolData::from_tool(entry.tool),
            presets: entry.presets,
            demo: false,
            notes: String::new(),
            group: None,
        }
    }
}

impl Default for ToolLibrary {
    /// An empty library.
    fn default() -> Self {
        ToolLibrary {
            json_schema: None,
            schema: TOOLS_SCHEMA.to_owned(),
            name: None,
            tools: Vec::new(),
            lasers: Vec::new(),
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
    /// unique), each tool's data and its presets. T numbers may be missing or repeat.
    pub fn validate(&self) -> Vec<DataError> {
        let mut errs = Vec::new();
        if self.schema != TOOLS_SCHEMA {
            errs.push(DataError::at(
                code::SCHEMA_VERSION,
                "/schema",
                format!("expected `{TOOLS_SCHEMA}`, found `{}`", self.schema),
            ));
        }
        if let Some(name) = &self.name {
            errs.extend(name_problem("/name".to_owned(), name, "library name"));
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
        if self.lasers.len() > MAX_LIBRARY_TOOLS {
            errs.push(DataError::at(
                code::TOO_LARGE,
                "/lasers",
                format!(
                    "{} lasers; a library holds at most {MAX_LIBRARY_TOOLS}",
                    self.lasers.len()
                ),
            ));
            return errs;
        }
        let mut ids = BTreeSet::new();
        for (i, t) in self.tools.iter().enumerate() {
            let at = ptr("/tools", i);
            errs.extend(id_problem(ptr(&at, "id"), &t.id, &mut ids, "tool"));
            if let Some(group) = &t.group {
                errs.extend(name_problem(ptr(&at, "group"), group, "group"));
            }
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
            // A tool without a T number is checked as if it had T1: the number's own check
            // (above 0) applies only to a number given.
            let tool = t.tool.in_job(t.tool.number.unwrap_or(1));
            errs.extend(tool_problems(&at, &tool, &t.presets));
        }
        for (i, l) in self.lasers.iter().enumerate() {
            let at = ptr("/lasers", i);
            errs.extend(id_problem(ptr(&at, "id"), &l.id, &mut ids, "tool"));
            errs.extend(laser_problem(&at, &l.laser));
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

    pub fn laser(&self, id: &str) -> Option<&LibraryLaser> {
        self.lasers.iter().find(|l| l.id == id)
    }
}
