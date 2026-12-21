//! Located errors and warnings, with the codes of gcode.md §6.

use std::fmt;

/// Diagnostic codes. `E-…` codes are errors (the read fails), `W-…` codes are warnings (the read
/// succeeds and the warning is listed). The catalogue and its sources are in gcode.md §6.
pub mod code {
    /// `(` not closed on its line, `(` nested in a comment, or a stray `)`.
    pub const E_PAREN: &str = "E-PAREN";
    /// `%` delimiter misuse: an opening `%` without a closing one, or a `%` after content.
    pub const E_PERCENT: &str = "E-PERCENT";
    /// A malformed or out-of-range number.
    pub const E_NUM: &str = "E-NUM";
    /// An unknown letter or character, a letter without a value, or a word with no effect.
    pub const E_WORD: &str = "E-WORD";
    /// A letter twice, two codes of one modal group, or more than 4 M words in one block.
    pub const E_DUPWORD: &str = "E-DUPWORD";
    /// A code the active profile does not support, or that this reader does not interpret.
    pub const E_UNSUPPORTED: &str = "E-UNSUPPORTED";
    /// A group 0 and a group 1 code on one line, both using axis words.
    pub const E_G0G1: &str = "E-G0G1";
    /// Axis words while no motion mode is active (G80, or none set yet).
    pub const E_G80AXIS: &str = "E-G80AXIS";
    /// An arc without its in-plane centre offsets.
    pub const E_ARC_NOOFFSET: &str = "E-ARC-NOOFFSET";
    /// An arc centre word for the axis normal to the arc plane (K on G17, J on G18, I on G19)
    /// on a profile with `arc_offplane_error` (RS274NGC).
    pub const E_ARC_OFFPLANE: &str = "E-ARC-OFFPLANE";
    /// An arc whose start and end radii differ by more than the profile tolerance, or a zero radius.
    pub const E_ARC_RADIUS: &str = "E-ARC-RADIUS";
    /// An R-format arc with end = start, or R mixed with I/J/K or P.
    pub const E_ARC_R: &str = "E-ARC-R";
    /// A P (turns) word on G2/G3 in a profile without it.
    pub const E_ARC_P: &str = "E-ARC-P";
    /// An arc block with a rotary axis word (architecture §7).
    pub const E_ARC_ROTARY: &str = "E-ARC-ROTARY";
    /// A G93 feed move without F in its block.
    pub const E_INVTIME_F: &str = "E-INVTIME-F";
    /// A feed move with F never set (in the active feed mode), or F = 0.
    pub const E_FEED: &str = "E-FEED";
    /// G53 without G0/G1, under G91, with rotary words, or without a known WCS origin.
    pub const E_G53: &str = "E-G53";
    /// Cutter radius compensation G41/G42/G41.1/G42.1.
    pub const E_COMP: &str = "E-COMP";
    /// Units changed after the first motion (strict profiles), or while a feed rate is set (every
    /// profile: the stored F would mean two feeds 25.4 times apart).
    pub const E_UNITS_MID: &str = "E-UNITS-MID";
    /// The WCS changed after the first motion: the reader cannot know the new position.
    pub const E_WCS_MID: &str = "E-WCS-MID";
    /// Expressions, parameters, O-words or checksums (`#`, `[`, `]`, `O`, `*`).
    pub const E_CONSTRUCT: &str = "E-CONSTRUCT";
    /// Motion after a G28/G30 move: it starts from a stored position the reader cannot know.
    pub const E_REFPOS: &str = "E-REFPOS";
    /// A value out of its range (negative F or S, a non-integer T, a missing or negative dwell).
    pub const E_VALUE: &str = "E-VALUE";
    /// A cap of [`crate::Limits`] exceeded (line length, line count, event count).
    pub const E_LIMIT: &str = "E-LIMIT";
    /// A word for an axis the machine does not have (architecture §12; shared code).
    pub const UNSUPPORTED_AXIS_MODE: &str = "unsupported_axis_mode";

    /// Motion before any G20/G21.
    pub const W_NOUNITS: &str = "W-NOUNITS";
    /// An arc before G90.1/G91.1 on a profile where the arc distance mode is configurable.
    pub const W_NOARCMODE: &str = "W-NOARCMODE";
    /// G28, G30, G28.1 or G30.1 present (semantics differ between controllers, gcode.md §2).
    pub const W_G28: &str = "W-G28";
    /// An R-format arc near 180° or 360°.
    pub const W_RARC: &str = "W-RARC";
    /// A line longer than the profile's limit.
    pub const W_LONGLINE: &str = "W-LONGLINE";
    /// A line number with more than 5 digits.
    pub const W_NDIGITS: &str = "W-NDIGITS";
    /// Words after M2/M30 or after the closing `%`: not read, so not verified. Blank lines and
    /// comments there give no warning.
    pub const W_AFTEREND: &str = "W-AFTEREND";
    /// A block delete `/` line (the reader executes it; the controller's switch decides).
    pub const W_BLOCKDEL: &str = "W-BLOCKDEL";
    /// M7 and M8 on one line.
    pub const W_M7M8: &str = "W-M7M8";
    /// Path control G61.1/G64, or G61 where the profile does not document it as exact path (how
    /// the controller blends corners is configuration).
    pub const W_PATHCTL: &str = "W-PATHCTL";
    /// A U/V/W word, ignored (lenient profiles only; strict ones give `unsupported_axis_mode`).
    pub const W_UVW: &str = "W-UVW";
    /// A line starting with `%` followed by text, read as a Mach-style comment (lenient only).
    pub const W_PCTCOMMENT: &str = "W-PCTCOMMENT";
    /// An arc centre offset for the axis normal to the arc plane, ignored (profiles without
    /// `arc_offplane_error`).
    pub const W_ARC_OFFPLANE: &str = "W-ARC-OFFPLANE";
    /// More warnings than `Limits::max_warnings`; the rest are counted, not listed.
    pub const W_LIMIT: &str = "W-LIMIT";
    /// M3 in laser mode: constant power, which keeps the beam burning while the machine stands
    /// still or slows down (laser mode reads M4, dynamic power).
    pub const W_LASERM3: &str = "W-LASERM3";
}

/// An error or warning at a 1-based line and byte column (column 1 when the whole line is meant).
/// Line 0 means the problem is in the arguments (profile or machine), not in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(
        code: &'static str,
        line: usize,
        column: usize,
        message: impl Into<String>,
    ) -> Self {
        Diagnostic {
            code,
            line,
            column,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at line {}, column {}: {}",
            self.code, self.line, self.column, self.message
        )
    }
}

impl std::error::Error for Diagnostic {}

/// Collects warnings up to a cap; beyond it they are counted and summarised by one `W-LIMIT`.
pub(crate) struct Sink {
    list: Vec<Diagnostic>,
    max: usize,
    dropped: usize,
    first_dropped_line: usize,
}

impl Sink {
    pub(crate) fn new(max: usize) -> Self {
        Sink {
            list: Vec::new(),
            max,
            dropped: 0,
            first_dropped_line: 0,
        }
    }

    pub(crate) fn push(&mut self, d: Diagnostic) {
        if self.list.len() < self.max {
            self.list.push(d);
        } else {
            if self.dropped == 0 {
                self.first_dropped_line = d.line;
            }
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Diagnostic> {
        if self.dropped > 0 {
            self.list.push(Diagnostic::new(
                code::W_LIMIT,
                self.first_dropped_line,
                1,
                format!(
                    "{} more warnings from here on are not listed (limit {})",
                    self.dropped, self.max
                ),
            ));
        }
        self.list
    }
}
