//! Controller dialects as data (architecture §6). One value per controller; the writer is generic.

mod fluidnc;
mod grbl;
mod linuxcnc;
mod smoothieware;

pub use fluidnc::fluidnc;
pub use grbl::grbl_1_1;
pub use linuxcnc::linuxcnc;
pub use smoothieware::smoothieware;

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
    /// An inverse-time F (`G93`, 1/min): 3 on every dialect (D67, architecture §6).
    pub feed_inverse: usize,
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
/// left out only where architecture §6 says "where supported", or where the owner decided it
/// for that controller (`g40`, `g80`: D102 for stock Smoothieware).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supports {
    pub g91_1: bool,
    pub g49: bool,
    /// G94, feed per minute, in the preamble.
    pub g94: bool,
    /// G40, cancel cutter compensation, in the preamble.
    pub g40: bool,
    /// G80, cancel canned cycle, in the preamble.
    pub g80: bool,
    /// G61 is documented as exact-path mode, so the preamble sets it (D29, gcode.md §1).
    pub g61: bool,
    pub m6: bool,
    pub m7: bool,
    pub m8: bool,
    /// M4, the spindle turning counter-clockwise: without it a counter-clockwise spindle start
    /// is an error, never an M3.
    pub m4: bool,
    /// M30 ends the program. Without it a file ends after its postamble with no end word
    /// (D101: stock Smoothieware documents M30 as deleting a file).
    pub m30: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dialect {
    pub id: &'static str,
    pub units: Units,
    pub decimals: Decimals,
    /// Whether the controller's arc semantics are verified (architecture §6): IR arcs are then
    /// written as G2/G3 in the G17 plane with incremental I/J, otherwise as chords.
    pub arcs: bool,
    /// How far (mm) the path the controller follows for a move that turns a rotary joint in a
    /// `Simultaneous` block may lie from the IR's path: the joint-space subdivision bound and the
    /// rounding of the written words together (architecture §6's dialect table, §12.1):
    /// [`LINEARIZE_TOL_MM`] on every dialect.
    pub linearize_tol: f64,
    /// The controller setting for how closely it cuts an arc, if it has one the machine
    /// definition must state: `None` asks nothing of the machine.
    pub arc_segments: Option<ArcSegments>,
    pub comments: Comments,
    pub max_line_len: usize,
    pub tool_change: ToolChange,
    pub supports: Supports,
    /// How the controller runs a laser, if it does: `None` refuses laser work as `unsupported`.
    pub laser: Option<LaserOutput>,
    /// Why the dialect has no acceptance run on a controller (gcode.md §9), if it has none: each
    /// file's header says so, and the dialect has no acceptance set. `None` for a dialect that is
    /// accepted, or will be, on the owner's controller or its official simulator.
    pub not_accepted: Option<&'static str>,
    /// A setting of the controller's configuration the program relies on and cannot show, named
    /// in each file's header (`Controller config: …`), as the arc tolerance of `arc_segments`
    /// is. `None` for a dialect whose programs rely on no such setting.
    pub config_note: Option<&'static str>,
    /// How the controller takes rotary words, filled only once gcode.md verifies its facts
    /// (architecture §12.1): `None` refuses a rotary setup and a reorientation as `unsupported`.
    pub rotary: Option<RotaryOutput>,
}

/// How a controller moves a rotary axis to a word (architecture §6, §12.1; gcode.md §2 item 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// The word is the unwrapped angle and the axis moves linearly to it: A720 is two turns.
    Continuous,
    /// The axis takes the shorter way to the angle modulo 360°.
    Shortest,
    /// The word's magnitude is the angle modulo 360° and its sign the direction.
    Signed,
}

/// A controller's rotary words (architecture §6). The posts write for `Wrap::Continuous` only
/// (D66); a feed move with rotary motion is written in inverse time (`G93`, D67) only where
/// `inverse_time` is verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RotaryOutput {
    /// The axis letters the controller documents as rotary words.
    pub letters: &'static [&'static str],
    pub wrap: Wrap,
    /// Whether the post writes inverse-time feed (`G93`) for a feed move with rotary motion
    /// (module `inverse`): only once the controller's `G93` is documented (gcode.md §2 item 15)
    /// and checked on its hardware or official simulator (roadmap M7.2); `false` otherwise, and
    /// such a move is `unsupported`.
    pub inverse_time: bool,
    /// The controller setting a rotary file's header names, with `{axis}` for the letter: what
    /// the controller's configuration must hold for `wrap` to be true.
    pub config_note: &'static str,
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

/// The `linearize_tol` of every dialect (mm): architecture §6's dialect-table value. Its
/// consequences for inch output and for tips far from a rotary axis are owner question D146.
pub const LINEARIZE_TOL_MM: f64 = 0.002;

/// Every dialect of this build.
pub fn all() -> Vec<Dialect> {
    vec![grbl_1_1(), linuxcnc(), fluidnc(), smoothieware()]
}

pub fn by_id(id: &str) -> Option<Dialect> {
    all().into_iter().find(|d| d.id == id)
}

/// GRBL 1.1's arc tolerance `$12` when its configuration does not set it (mm, GRBL's
/// documented default; the owner's value in D112 (a)). GRBL cuts an arc as line segments within
/// it, and the verifier blocks GRBL arcs on a machine that does not state it.
pub const GRBL_ARC_TOLERANCE_MM: f64 = 0.002;

/// The arc tolerance the controller of dialect `id` cuts arcs with when its configuration does
/// not set it (mm), for a machine that is moved onto that controller without stating one (the
/// corpus runs a part on every dialect): the [`ArcSegments`] default of a dialect that has them,
/// [`GRBL_ARC_TOLERANCE_MM`] on GRBL 1.1, `None` for a controller that cuts arcs exactly or an
/// unknown id.
///
/// Only for the corpus's runs of a part on other dialects (engine `corpus_tests::ctx_on`, xtask
/// `machines_on`). It must never stand in for a user machine's missing
/// `controller.arc_tolerance_mm`: that machine states the value of its own controller, or its
/// arcs are blocked (D112 (a); assuming the default, D112 (b), was rejected).
pub fn default_arc_tolerance_mm(id: &str) -> Option<f64> {
    let d = by_id(id)?;
    match d.arc_segments {
        Some(a) => Some(a.default_mm),
        None if d.id == "grbl-1.1" => Some(GRBL_ARC_TOLERANCE_MM),
        None => None,
    }
}
