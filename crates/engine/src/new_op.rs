//! The entry a new operation starts with (M2l.18; D155, D164): a pocket and a Z-level roughing
//! without adaptive passes start with a helix that falls back to a plunge where an area has no
//! room for it (`linking.entry.helix.or_plunge`, D164 (b)). `op.add` writes it into an
//! operation that names no entry, so the CLI, MCP and the desktop app's editor (which shows the
//! same helix, `pathcraft_ui_egui::prefs::new_op`) make the same default. The format's default
//! for an operation without `entry` stays a plunge, so no job already written changes.

pub use pathcraft_job::Entry;
use pathcraft_tool::Tool;
use serde_json::Value;

/// The helix's angle, degrees (D164 (a)): a gentle entry for a flat end mill into closed
/// material; a tool whose ramp limit is lower gets its limit.
pub const HELIX_ANGLE_DEG: f64 = 3.0;

/// The helix's radius as a share of the tool's radius (D164 (a)): half of it, so the helix
/// leaves no core standing in its middle.
pub const HELIX_R_OF_TOOL_RADIUS: f64 = 0.5;

/// Whether a new operation of `kind` (its `kind` member as the job file writes it) starts with
/// the helix: a pocket, and a Z-level roughing without adaptive passes. Adaptive clearing enters
/// on its own (D71); every other kind keeps the format's default.
pub fn takes_helix(kind: &Value) -> bool {
    let Some(o) = kind.as_object().filter(|o| o.len() == 1) else {
        return false;
    };
    match o.iter().next() {
        Some((k, _)) if k == "pocket" => true,
        Some((k, body)) if k == "zlevel" => body.get("adaptive").is_none_or(Value::is_null),
        _ => false,
    }
}

/// The helix a new pocket or roughing with `tool` starts with: at [`HELIX_ANGLE_DEG`], or the
/// tool's ramp limit where that is lower, of radius [`HELIX_R_OF_TOOL_RADIUS`] × the tool's
/// effective radius, falling back to a plunge where an area has no room. `None` for a tool that
/// may not ramp at all (its limit is 0) or without a usable diameter.
pub fn helix(tool: &Tool) -> Option<Entry> {
    let angle = HELIX_ANGLE_DEG.min(tool.ramp_limit());
    let r = HELIX_R_OF_TOOL_RADIUS * tool.effective_diameter() / 2.0;
    (angle.is_finite() && angle > 0.0 && r.is_finite() && r > 0.0).then_some(Entry::Helix {
        r,
        angle,
        or_plunge: true,
    })
}

/// `op` (an operation as the job file writes it, for `op.add`) with the helix as its entry when
/// it names none, its kind takes one and `tools` holds its tool.
pub(crate) fn with_default_entry(op: &mut Value, tools: &[pathcraft_job::ToolEntry]) {
    if op.pointer("/linking/entry").is_some() || !takes_helix(&op["kind"]) {
        return;
    }
    let Some(id) = op["tool"].as_str() else {
        return;
    };
    let Some(entry) = tools
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| helix(&t.tool))
    else {
        return;
    };
    let Ok(value) = serde_json::to_value(entry) else {
        return;
    };
    if let Some(o) = op.as_object_mut() {
        let linking = o
            .entry("linking")
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if let Some(l) = linking.as_object_mut() {
            l.insert("entry".into(), value);
        }
    }
}

#[cfg(test)]
#[path = "new_op_tests.rs"]
mod tests;
