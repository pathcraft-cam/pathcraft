//! Controller dialects as data (architecture §6). One value per controller; the writer is generic.

mod grbl;
mod linuxcnc;

pub use grbl::grbl_1_1;
pub use linuxcnc::linuxcnc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Mm,
    Inch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimals {
    pub mm: usize,
    pub inch: usize,
    pub deg: usize,
    pub feed_mm: usize,
    pub feed_inch: usize,
    pub rpm: usize,
    /// Dwell seconds.
    pub seconds: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comments {
    Paren,
    Semicolon,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolChange {
    M6,
    M6Probe,
    PauseM0,
    SplitFiles,
}

/// Words a controller documents (gcode.md §1–2). Mandatory preamble words a controller lacks are
/// left out only where architecture §6 says "where supported".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supports {
    pub g91_1: bool,
    pub g49: bool,
    /// G61 is documented as exact-path mode, so the preamble sets it (D29, gcode.md §1).
    pub g61: bool,
    pub m6: bool,
    pub m7: bool,
    pub m8: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dialect {
    pub id: &'static str,
    pub units: Units,
    pub decimals: Decimals,
    /// Whether the controller's arc semantics are verified (architecture §6): IR arcs are then
    /// written as G2/G3 in the G17 plane with incremental I/J, otherwise as chords.
    pub arcs: bool,
    pub comments: Comments,
    pub max_line_len: usize,
    pub tool_change: ToolChange,
    pub supports: Supports,
}

/// Every dialect of this build.
pub fn all() -> Vec<Dialect> {
    vec![grbl_1_1(), linuxcnc()]
}

pub fn by_id(id: &str) -> Option<Dialect> {
    all().into_iter().find(|d| d.id == id)
}
