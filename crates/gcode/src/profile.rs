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
/// every unknown code) are listed in architecture §7; a flag here can only take a code or a
/// form away, except [`Profile::g43_loaded_tool`], which reads one form of G43 on a machine with
/// a tool table.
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
    /// Comments in parentheses are read. Off where the controller's documentation gives `;` as
    /// its only comment form (Smoothieware): what such a controller does with the text between
    /// the parentheses is not documented, so a `(` is an error, also after the program end,
    /// where a `( … )` is then words (`W-AFTEREND`). Such a profile reads no `MSG,` message
    /// either, which is a form of the comment in parentheses.
    pub paren_comments: bool,
    /// Lowercase word letters are read like uppercase ones (NIST §3.3). Off where the
    /// controller reserves lowercase for its console commands (Smoothieware).
    pub lowercase: bool,
    /// N line numbers are read. Off where the controller's documentation does not have them.
    pub line_numbers: bool,
    /// `%` lines are read as program markers. Off where the controller's documentation does
    /// not have them.
    pub percent: bool,
    /// A block with axis or arc words and no G0/G1/G2/G3 runs in the motion mode of the blocks
    /// before it (NIST §3.3.7). Off where that is not documented for every motion (Smoothieware:
    /// G2/G3 are not modal, and a line under a modal G0/G1 needs a leading space): every motion
    /// block then needs its motion word.
    pub modal_motion: bool,
    /// An F word is read in any block. Off where the documentation does not say whether G0 and
    /// G1 share one feed value (Smoothieware: an F on G0 "is remembered by subsequent
    /// commands"): F is then read only in a G1/G2/G3 block, where both readings agree.
    pub f_any_block: bool,
    /// A T word is read as a tool selection. Off where T is something else (Smoothieware: it
    /// selects the tool "for the commands that follow", an extruder on a printer).
    pub t_word: bool,
    /// G2/G3 accept an R word (radius format).
    pub arc_r: bool,
    /// G codes this profile takes away beyond the flags above, in tenths (G91.1 = 911), each
    /// with the reason its error gives.
    pub g_refused: &'static [(u16, &'static str)],
    /// The same for M codes (M30 = 300).
    pub m_refused: &'static [(u16, &'static str)],
    /// A program that ends without a program end word (M2/M30) fails at its last line
    /// (`E-UNSUPPORTED`). For a controller whose files must end with one; off on every
    /// built-in profile. Stock Smoothieware documents no end word, and its files end without
    /// one (owner decision D101).
    pub end_required: bool,
    /// The controller cuts G2/G3 as line segments within an accuracy it is set up with, which
    /// the program text does not show (D94): FluidNC (`arc_tolerance_mm`, FNC-CFG),
    /// Smoothieware (SMO-G2), Makera's branch of it, and GRBL 1.1 (`$12`, owner decision
    /// D112). Such a profile needs [`Profile::arc_tolerance_mm`] stated before the oracle
    /// accepts an arc. Off on RS274NGC.
    pub arc_chords: bool,
    /// The controller's own name for the setting behind [`Profile::arc_tolerance_mm`], named
    /// in the `arc_tolerance` block so the user knows which value to state: GRBL's `$12`
    /// (D112). `None` where the profile records no name.
    pub arc_tolerance_setting: Option<&'static str>,
    /// How closely the controller, as the machine is set up, follows an arc with the line
    /// segments it cuts it into (mm; FluidNC's `arc_tolerance_mm`, D94): the cut arc may lie
    /// inside the programmed one by up to this value, which the text does not show. `None`:
    /// not stated (every built-in profile; the engine sets it from the machine definition).
    pub arc_tolerance_mm: Option<f64>,
    /// An arc centre word for the axis normal to the arc plane (K on G17, J on G18, I on G19)
    /// is an error (`E-ARC-OFFPLANE`): LinuxCNC's centre-format arcs take only the in-plane
    /// words, and its interpreter refuses the others (owner decision, issue #12). Off, the word
    /// is ignored with `W-ARC-OFFPLANE`. On for RS274NGC only.
    pub arc_offplane_error: bool,
    /// `G43 H<n>` is read when the machine has a tool table ([`Profile::tool_table`]) and n is
    /// the tool loaded by the last M6; every other G43 form is refused (owner decision, issue
    /// #12; gcode.md §2 item 9). On for RS274NGC only.
    pub g43_loaded_tool: bool,
    /// The machine's controller has a tool table that G43 applies: a machine fact, set with
    /// [`Profile::with_tool_table`] from the machine definition. Off on every built-in profile.
    pub tool_table: bool,
    /// In G94, a feed move that turns a rotary axis runs as LinuxCNC documents it: with X, Y
    /// or Z moving, F is the speed over their distance and the rotary axis starts and stops
    /// with them; with a rotary axis alone ("pure rotary motion") F is in degrees per minute
    /// (gcode.md §2 item 15 [V] LC-MC, LC-G). Off where the documentation does not say which
    /// distance F is for (grblHAL, FluidNC, Smoothieware [U]): the oracle cannot time such a
    /// move, so it refuses it (oracle.md §2 step 2, M7.6). G93 times a move whatever the
    /// distance, on every profile that has it. On for RS274NGC only.
    pub rotary_feed_per_minute: bool,
}

const SMO_UNLISTED: &str = "not in Smoothieware's list of supported codes";
const SMO_G30: &str = "G30 probes in Z on Smoothieware, and G30.1 is not in V1";
const MKR_UNLISTED: &str = "not in Makera's list of supported codes";

/// Smoothieware V1: listed are G0–G4, G17–G21, G28 and its subcodes, G53, G54–G59.3, G90, G91
/// and G94, and of the M codes of the reader M3, M5 and M9.
const SMOOTHIEWARE_G_REFUSED: &[(u16, &str)] = &[
    (400, SMO_UNLISTED),
    (490, SMO_UNLISTED),
    (800, SMO_UNLISTED),
    (911, SMO_UNLISTED),
    (300, SMO_G30),
    (301, SMO_G30),
];
const SMOOTHIEWARE_M_REFUSED: &[(u16, &str)] = &[
    (0, SMO_UNLISTED),
    (20, SMO_UNLISTED),
    (
        300,
        "M30 deletes a file from the SD card on Smoothieware; it does not end the program",
    ),
    (40, SMO_UNLISTED),
    (80, SMO_UNLISTED),
];

/// Makera: listed are G0–G4, G17–G21, G28, G53, G54, G90 and G91, and of the M codes of the
/// reader M3, M5, M6, M7, M9 and M30.
const MAKERA_G_REFUSED: &[(u16, &str)] = &[
    (400, MKR_UNLISTED),
    (490, MKR_UNLISTED),
    (800, MKR_UNLISTED),
    (911, MKR_UNLISTED),
    (940, MKR_UNLISTED),
    (550, MKR_UNLISTED),
    (560, MKR_UNLISTED),
    (570, MKR_UNLISTED),
    (580, MKR_UNLISTED),
    (590, MKR_UNLISTED),
    (591, MKR_UNLISTED),
    (592, MKR_UNLISTED),
    (593, MKR_UNLISTED),
    (281, MKR_UNLISTED),
    (300, MKR_UNLISTED),
    (301, MKR_UNLISTED),
];
const MAKERA_M_REFUSED: &[(u16, &str)] = &[
    (0, MKR_UNLISTED),
    (20, MKR_UNLISTED),
    (40, MKR_UNLISTED),
    (80, MKR_UNLISTED),
    (
        60,
        "M6 is documented for the Carvera's tool magazine; what it does on a Z1 is not documented",
    ),
];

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
            paren_comments: true,
            lowercase: true,
            line_numbers: true,
            percent: true,
            modal_motion: true,
            f_any_block: true,
            t_word: true,
            arc_r: true,
            g_refused: &[],
            m_refused: &[],
            end_required: false,
            arc_chords: false,
            arc_tolerance_setting: None,
            arc_tolerance_mm: None,
            arc_offplane_error: true,
            g43_loaded_tool: true,
            tool_table: false,
            rotary_feed_per_minute: true,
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
            // GRBL cuts G2/G3 as segments within `$12` (default 0.002 mm), a setting the file
            // does not show: the machine states it, or the first arc is a block (D112, as D94).
            arc_chords: true,
            arc_tolerance_setting: Some("$12"),
            arc_offplane_error: false,
            g43_loaded_tool: false,
            rotary_feed_per_minute: false,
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
            arc_chords: true,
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
            arc_offplane_error: false,
            g43_loaded_tool: false,
            rotary_feed_per_minute: false,
            ..Profile::rs274ngc()
        }
    }

    /// Stock Smoothieware V1 in its CNC build with `grbl_mode` on, as its documentation gives
    /// it, and nothing the documentation does not state (oracle.md §2 step 1 has the table).
    /// Sources, read 2026-12-09: SMO (smoothieware.org/supported-g-codes), SMO-G2
    /// (smoothieware.org/g2 and /g3), SMO-G28 (/g28), SMO-G30 (/g30), SMO-GRBL (/grbl-mode).
    ///
    /// - Listed and read: G0–G4, G17–G21, G54–G59.3, G90, G91, G94, M3 with S, M5, M9 (SMO).
    ///   G4's P is seconds in grbl mode (SMO). G28 and its subcodes warn as on every profile
    ///   (`W-G28`): G28 parks or homes by a setting (SMO-GRBL, SMO-G28).
    /// - Not listed, so errors: G40, G49, G80, G90.1, G91.1, G93, G95, G61, G61.1, G64, G98,
    ///   G99, M0, M1, M2, M4, M6, M7, M8, M60 (SMO). **M30 is an error**: it deletes a file
    ///   from the SD card (SMO). So the documentation has no program end word, and a file
    ///   ends without one: its text simply ends (owner decision D101). The preamble carries
    ///   neither G40 nor G80 (D102): both are entries of `SMOOTHIEWARE_G_REFUSED`.
    /// - G30 is an error: it probes (SMO-G30). G53 is an error: it acts on "the directly
    ///   following G0/G1", which may be the next line (SMO). T is an error: it selects the
    ///   tool "for the commands that follow" and "is not compatible with the G-code spec" (SMO).
    /// - Arcs: I, J and K are offsets from the start point (SMO-G2), and no word changes that,
    ///   so G91.1 is not written and not read. V1 reads the R word (SMO-G2). No P word. No
    ///   check of the end point's radius is documented, so the tolerance is the NIST value, as
    ///   on FluidNC. The arc is cut as line segments within a configured accuracy the page
    ///   does not name for V1 (SMO-G2), which the reader cannot see.
    /// - G0 and G1 are modal, G2 and G3 are not, and a line under a modal code needs a space
    ///   in front (SMO): every motion block needs its motion word here.
    /// - F on G0 "is remembered by subsequent commands" and G1 "takes the same F parameter"
    ///   (SMO), which does not say whether the two share one value: F is read only in a
    ///   G1/G2/G3 block.
    /// - Comments run from `;` to the end of the line; parentheses are not mentioned (SMO).
    ///   G-code is uppercase, "lowercase is reserved for commands" (SMO). N numbers and `%` are
    ///   not mentioned. The line limit is not documented: 70 characters is PathCraft's output
    ///   limit [J].
    /// - It starts in millimetres, G90 and G54 (SMO).
    pub fn smoothieware() -> Self {
        Profile {
            id: "smoothieware",
            line_len_warn: 70,
            arc_chords: true,
            arc_turns: false,
            g90_1: false,
            g93: false,
            g95: false,
            g53: false,
            g61: false,
            g61_exact_path: false,
            g61_1: false,
            g64: false,
            g98_g99: false,
            m1: false,
            m6: false,
            m7: false,
            m60: false,
            paren_comments: false,
            lowercase: false,
            line_numbers: false,
            percent: false,
            modal_motion: false,
            f_any_block: false,
            t_word: false,
            arc_r: true,
            g_refused: SMOOTHIEWARE_G_REFUSED,
            m_refused: SMOOTHIEWARE_M_REFUSED,
            // D101: a stock Smoothieware file has no end word.
            end_required: false,
            arc_offplane_error: false,
            g43_loaded_tool: false,
            rotary_feed_per_minute: false,
            ..Profile::rs274ngc()
        }
    }

    /// Makera's branch of Smoothieware on the Z1 and Z1 Pro, as Makera's code list gives it
    /// (MKR-CODES: wiki.makera.com/en/supported-codes, last edited 2026-02-04, read
    /// 2026-12-09). The page is written for the Carvera and sends the reader to Smoothieware's
    /// page for "the original code support"; the Z1 firmware's README names it as its code
    /// list. Where it is silent the profile is the Smoothieware one or stricter.
    ///
    /// - Listed and read: G0–G4 (G4 `P<seconds>`), G17–G21, G54, G90, G91, M3 with S, M5, M7
    ///   ("Starts the airflow", read as the mist output), M9, and **M30** ("End of the
    ///   program, no action"). G28 ("goto clearance position") warns as on every profile.
    /// - Not listed, so errors: what Smoothieware does not list, and G94, G55–G59.3, G28.1,
    ///   G30. M6 is listed for the Carvera's tool magazine ("Auto tool change"); what it does
    ///   on a Z1, which has none, is not documented, so M6 and T are errors.
    /// - Arcs: "relative coordinates IJ" (MKR-CODES). The R word is not mentioned: an error.
    ///   The radius tolerance is the NIST value; the chord error of the cut arc is not
    ///   documented.
    /// - Modal motion, the feed of G0 and G1, uppercase, N numbers, `%` and G53 as on
    ///   Smoothieware (the page repeats SMO's sentences on F and G53 and drops its notes on
    ///   modal motion).
    /// - Comments are not mentioned at all: `;` is read because Smoothieware documents it [J],
    ///   and parentheses are an error.
    /// - Makera's own codes (G32 height map, G38, M3xx, M4xx, M8xx, M600) are unknown codes,
    ///   so errors. With a G32 height map on, the cut Z follows a probed surface no program
    ///   shows: an assumption about the machine the reader cannot check.
    pub fn makera() -> Self {
        Profile {
            id: "makera",
            m7: true,
            arc_r: false,
            g_refused: MAKERA_G_REFUSED,
            m_refused: MAKERA_M_REFUSED,
            ..Profile::smoothieware()
        }
    }

    /// The reader profile of a controller dialect by its id (`controller.dialect` of a
    /// machine definition), without laser mode; `None` for an id with no profile. `linuxcnc`
    /// is read with the RS274NGC profile (gcode.md §1).
    pub fn for_dialect(id: &str) -> Option<Self> {
        Some(match id {
            "grbl-1.1" => Profile::grbl_1_1(),
            "linuxcnc" | "rs274ngc" => Profile::rs274ngc(),
            "fluidnc" => Profile::fluidnc(),
            "smoothieware" => Profile::smoothieware(),
            "makera" => Profile::makera(),
            _ => return None,
        })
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

    /// The same profile for a machine with (`true`) or without a tool table (see
    /// [`Profile::tool_table`]).
    pub fn with_tool_table(self, tool_table: bool) -> Self {
        Profile { tool_table, ..self }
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
