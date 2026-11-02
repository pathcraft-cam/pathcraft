//! The published JSON Schemas of the data files (architecture §3), generated from the types.
//! Snapshots live in `schemas/` at the repository root; a test keeps them in step.

use crate::Job;
use crate::Machine;
use crate::ToolLibrary;

/// The JSON Schema of `pathcraft.job/1`, pretty-printed with a final newline.
pub fn job() -> String {
    pretty(&schemars::schema_for!(Job))
}

/// The JSON Schema of `pathcraft.machine/1`, pretty-printed with a final newline.
pub fn machine() -> String {
    pretty(&schemars::schema_for!(Machine))
}

/// The JSON Schema of `pathcraft.tools/1`, the user's tool library, pretty-printed with a final
/// newline.
pub fn tools() -> String {
    pretty(&schemars::schema_for!(ToolLibrary))
}

fn pretty(s: &schemars::Schema) -> String {
    let mut out = serde_json::to_string_pretty(s).unwrap_or_default();
    out.push('\n');
    out
}
