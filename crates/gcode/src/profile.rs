//! Dialect profiles, machine facts and caps: what the reader must know beyond the text.

use crate::event::Joints;
use pathcraft_geom::Vec3;

/// The length unit of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Mm,
    Inch,
}

impl Units {
    pub fn to_mm(self) -> f64 {
        match self {
            Units::Mm => 1.0,
            Units::Inch => 25.4,
        }
    }
}

/// A controller dialect as the reader sees it (architecture §7, gcode.md §3–5). The oracle
/// passes the target controller's profile and reads strictly (oracle.md §2, step 1).
///
/// Codes that no profile accepts (G41/G42, G43, G10, G92, G38.x, canned cycles, M48/M49, and
/// every unknown code) are listed in architecture §7; a flag here can only take a code away.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Machine name of the profile, e.g. `grbl-1.1`.
    pub id: &'static str,
    /// Strict reading: whitespace inside a word, a `%` line with text, a unit change after
    /// motion and U/V/W words are errors instead of being accepted (with a warning where
    /// gcode.md §3 asks for one).
    pub strict: bool,
    /// The units assumed before G20/G21 (always with `W-NOUNITS` on the first motion).
    pub default_units: Units,
    /// Lines longer than this (in bytes) give `W-LONGLINE`.
    pub line_len_warn: usize,
    /// Largest accepted difference between the start and end radius of an arc in a mm program.
    pub arc_tol_mm: f64,
    /// The same in an inch program, in inches.
    pub arc_tol_inch: f64,
    /// G2/G3 accept a P word (number of turns).
    pub arc_turns: bool,
    /// The controller's arc distance mode is configuration, so arcs before G90.1/G91.1 give
    /// `W-NOARCMODE` (Mach, gcode.md §2 item 5).
    pub arc_mode_configurable: bool,
    /// G90.1 (absolute arc centres) is supported.
    pub g90_1: bool,
    /// G93 (inverse-time feed) is supported.
    pub g93: bool,
    /// G95 (feed per revolution) is supported.
    pub g95: bool,
    /// G53 (move in machine coordinates) is supported.
    pub g53: bool,
    pub g61: bool,
    /// The controller documents G61 as exact-path mode (the programmed path is the cut path),
    /// so G61 gives no `W-PATHCTL` (D29, gcode.md §1). G61.1 and G64 always warn.
    pub g61_exact_path: bool,
    pub g61_1: bool,
    pub g64: bool,
    /// G98/G99 (canned-cycle return mode) are accepted as modal state.
    pub g98_g99: bool,
    /// M1 (optional stop) is supported.
    pub m1: bool,
    /// M6 (tool change) is supported.
    pub m6: bool,
    /// M7 (mist coolant) is supported.
    pub m7: bool,
    /// M60 (pallet change stop) is supported.
    pub m60: bool,
    /// Laser mode (M5.11; oracle.md §2b): the spindle words drive a laser's beam. `S` is the
    /// beam's power on the controller's scale (the machine's S value of full power is
    /// `laser.s_full`), M4 is dynamic power (scaled with the actual speed, so the beam is dark
    /// while the machine stands still), M5 turns it off. The events stay `Spindle` events with
    /// `rpm` holding S. M3 (constant power, which keeps burning while the machine stands still
    /// or slows down) gives `W-LASERM3`. Off for every milling profile.
    pub laser: bool,
    /// A comment in parentheses that starts with `MSG` and one more character of any kind is a
    /// message, the text after that character (FluidNC writes `(MSG text)`, FNC-G). The NIST
    /// form `MSG,` is read on every profile.
    pub msg_any_separator: bool,
    /// M6 sets the spindle speed S to 0 (FluidNC, FNC-SP): the spindle words after a tool
    /// change run at S0 until the program gives a new S. The reader zeroes S at every M6, also
    /// where the controller would keep it (the same tool again), and before an M3/M4 of the
    /// same block, whose order with M6 the documentation does not give.
    pub m6_clears_speed: bool,
    /// G53 needs G0 or G1 in its own block. FluidNC's documentation shows `G53 X20` as a "G0
    /// move" without saying what the block does while G1 is the modal motion (FNC-G), so the
    /// reader does not pick one.
    pub g53_explicit_motion: bool,
    /// How closely the controller, as the machine is set up, follows an arc with the line
    /// segments it cuts it into (mm; FluidNC's `arc_tolerance_mm`, D94): the cut arc may lie
    /// inside the programmed one by up to this value, which the text does not show. `None`:
    /// not stated (every built-in profile; the engine sets it from the machine definition).
    pub arc_tolerance_mm: Option<f64>,
}

impl Profile {
    /// Strict RS274NGC (NISTIR 6556) with the LinuxCNC additions of gcode.md §4: the default.
    pub fn rs274ngc() -> Self {
        Profile {
            id: "rs274ngc",
            strict: true,
            default_units: Units::Mm,
            line_len_warn: 256,
            arc_tol_mm: 0.002,
            arc_tol_inch: 0.0002,
            arc_turns: true,
            arc_mode_configurable: false,
            g90_1: true,
            g93: true,
            g95: true,
            g53: true,
            g61: true,
            // NISTIR 6556 §3.5.14 and LinuxCNC: G61 is exact path mode.
            g61_exact_path: true,
            g61_1: true,
            g64: true,
            g98_g99: true,
            m1: true,
            m6: true,
            m7: true,
            m60: true,
            laser: false,
            msg_any_separator: false,
            m6_clears_speed: false,
            g53_explicit_motion: false,
            arc_tolerance_mm: None,
        }
    }

    /// GRBL 1.1 as documented in gcode.md §1–5: G91.1 only (no G90.1), no P word on arcs
    /// (GR-WIKI), no G64 (error 20), no canned cycles, no G95. M6 and M60 are not accepted:
    /// PathCraft never sends M6 to GRBL (split files, gcode.md §1), and GRBL's M6 behaviour is
    /// not verified. The arc tolerance is the NIST default, because GRBL's own is not documented
    /// in gcode.md. The 70-character line warning is PathCraft's output limit for the GRBL
    /// family [J].
    pub fn grbl_1_1() -> Self {
        Profile {
            id: "grbl-1.1",
            line_len_warn: 70,
            arc_turns: false,
            g90_1: false,
            g95: false,
            // GRBL accepts G61, but gcode.md records no verified exact-path meaning for it (D29:
            // GRBL gets neither word), so it keeps warning.
            g61_exact_path: false,
            g61_1: false,
            g64: false,
            g98_g99: false,
            m6: false,
            m60: false,
            ..Profile::rs274ngc()
        }
    }

    /// FluidNC as its documentation gives it (gcode.md §1–5, keys FNC-* and ESP32), and nothing
    /// the documentation does not state.
    ///
    /// - Arcs: centre format with a P word for the turns (FNC-G). Only G91.1 is listed (ESP32;
    ///   FNC-G names the modal group without members), so G90.1 is not accepted. The radius
    ///   tolerance is the NIST value: FluidNC documents `arc_tolerance_mm` as the accuracy of
    ///   its arc segments (FNC-CFG) and error 33 without a number (FNC-G), so its own check of
    ///   the radius is not documented.
    /// - Comments: `( )` and `;`, and `(MSG text)` as a message (FNC-G).
    /// - M6 is accepted (FNC-G) and sets S to 0 (FNC-SP). What else it does (a macro, a tool
    ///   changer, another spindle) is the machine's configuration (FNC-SP, FNC-ATC), which the
    ///   reader cannot see, as on every profile that accepts M6.
    /// - Listed and accepted: G93, G53 (with G0 or G1 in the block), M7. Not listed by FNC-G,
    ///   so not accepted: G61 (ESP32 lists it without a meaning), G61.1, G64, G95, G98/G99, M1,
    ///   M60. FluidNC's own codes (M7.1, M8.1, M61 to M73, G38.6 to G38.9), its parameters,
    ///   expressions and O-words, `$` commands and S clustering are errors like any code or
    ///   construct the reader cannot judge.
    /// - It starts in millimetres (FNC-G). Its line limit is not documented: the 70-character
    ///   warning is PathCraft's output limit for the GRBL family [J].
    pub fn fluidnc() -> Self {
        Profile {
            id: "fluidnc",
            line_len_warn: 70,
            arc_turns: true,
            g90_1: false,
            g95: false,
            g61: false,
            g61_exact_path: false,
            g61_1: false,
            g64: false,
            g98_g99: false,
            m1: false,
            m6: true,
            m60: false,
            msg_any_separator: true,
            m6_clears_speed: true,
            g53_explicit_motion: true,
            ..Profile::rs274ngc()
        }
    }

    /// The same profile in laser mode (see [`Profile::laser`]).
    pub fn laser_mode(self) -> Self {
        Profile {
            laser: true,
            ..self
        }
    }

    /// The same profile for a controller set up to cut arcs as line segments within `t` mm
    /// of them (`controller.arc_tolerance_mm`, D94); `None` when the machine states none.
    pub fn with_arc_tolerance(self, t: Option<f64>) -> Self {
        Profile {
            arc_tolerance_mm: t,
            ..self
        }
    }

    /// The same profile with strict reading switched off (for preview and hand edits, never for
    /// verification).
    pub fn lenient(self) -> Self {
        Profile {
            strict: false,
            ..self
        }
    }
}

/// Machine facts the text cannot carry.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    /// Where the program starts, in the program's WCS (mm and degrees). Its rotary fields say
    /// which rotary axes the machine has: `None` means no such axis, and a word for it is
    /// `unsupported_axis_mode`.
    pub start: Joints,
    /// The origin of the program's WCS in machine coordinates (mm), if known. G53 moves need it.
    pub wcs_origin: Option<Vec3>,
}

impl Machine {
    /// A 3-axis machine (no rotary axes) starting at `start`.
    pub fn three_axis(start: Vec3) -> Self {
        Machine {
            start: Joints::xyz(start),
            wcs_origin: None,
        }
    }
}

/// Caps on input-sized work (AGENTS.md rule 3). Exceeding one is an `E-LIMIT` error at the line
/// where it happens, never a truncation.
///
/// The reader keeps every event of a file in memory, so `max_events` bounds its largest
/// allocation: [`Limits::default`]'s events take at most [`MAX_DEFAULT_EVENT_BYTES`] (a test
/// holds the product of the cap and the event's size to it). A cap that let the vector outgrow
/// the machine's memory would end the process, which no caller can catch (issue #231).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Longest line, in bytes.
    pub max_line_len: usize,
    pub max_lines: usize,
    pub max_events: usize,
    /// Warnings listed; the rest are counted in one `W-LIMIT` warning.
    pub max_warnings: usize,
}

/// The most memory the events of one file may take under [`Limits::default`] (bytes).
pub const MAX_DEFAULT_EVENT_BYTES: usize = 1 << 30;

/// The default caps on lines and events, decided by the owner (D70): 4 million events are just
/// under 0.9 GB at 224 bytes each, about 300 times the largest corpus program (13 202 lines,
/// `17-hemisphere-r25`). The reader keeps every event in memory, so a higher cap needs a
/// streaming reader or a smaller event first; 20 million let a 100 MB file of short moves take
/// 4.5 GB and end the process (issue #231).
pub const DEFAULT_MAX_EVENTS: usize = 4_000_000;

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_line_len: 4096,
            max_lines: DEFAULT_MAX_EVENTS,
            max_events: DEFAULT_MAX_EVENTS,
            max_warnings: 1000,
        }
    }
}
