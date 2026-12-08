//! Controller dialects as data (architecture §6). One value per controller; the writer is generic.

mod fluidnc;
mod grbl;
mod linuxcnc;

pub use fluidnc::fluidnc;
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
    /// The controller setting for how closely it cuts an arc, if it has one the machine
    /// definition must state: `None` asks nothing of the machine.
    pub arc_segments: Option<ArcSegments>,
    pub comments: Comments,
    pub max_line_len: usize,
    pub tool_change: ToolChange,
    pub supports: Supports,
    /// How the controller runs a laser, if it does: `None` refuses laser work as `unsupported`.
    pub laser: Option<LaserOutput>,
}

/// A controller that cuts an arc as line segments within a tolerance of its configuration
/// (D94): the cut arc may lie inside the programmed one by up to that value, and the program
/// text does not show it. The machine definition states the value
/// (`controller.arc_tolerance_mm`); the post refuses a machine without one or with one the
/// controller cannot hold, and names the value in each file's header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcSegments {
    /// The controller's name of the setting, for the header and the error messages.
    pub setting: &'static str,
    /// The range the controller documents for it (mm).
    pub min_mm: f64,
    pub max_mm: f64,
    /// The value of a controller whose configuration does not set it (mm): what the corpus
    /// states for its machines on this dialect.
    pub default_mm: f64,
}

/// A controller's laser mode (architecture §6): the spindle words drive the beam. A laser file
/// arms the beam with M4 (dynamic power: dark at rest) and `S0`, writes each burning move's power
/// as `S` (power × the machine's `laser.s_full`) on its line, writes `S0` before every rapid and
/// `M5` to disarm, and has no spindle start, coolant or tool-change words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaserOutput {
    /// The controller setting that switches laser mode on, named in each laser file's header.
    pub mode_setting: &'static str,
    /// The controller setting that holds the S value of full power (the machine's `s_full`).
    pub full_power_setting: &'static str,
    /// Decimals of the S word.
    pub s_decimals: usize,
}

/// Every dialect of this build.
pub fn all() -> Vec<Dialect> {
    vec![grbl_1_1(), linuxcnc(), fluidnc()]
}

pub fn by_id(id: &str) -> Option<Dialect> {
    all().into_iter().find(|d| d.id == id)
}
