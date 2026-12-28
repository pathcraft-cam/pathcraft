//! Smoothieware: the stock firmware (`smoothieware`, M1.18) and the table that Makera's branch
//! of it shares (D100).
//!
//! Source: Smoothieware's documentation, read 2026-12-09 (gcode.md §8: SMO, the supported
//! G-codes; SMO-G2, the G2 and G3 pages; SMO-G28; SMO-G30; SMO-GRBL, grbl mode). No source code
//! was read. The oracle reads this dialect's files with `gcode::Profile::smoothieware`
//! (M1.19), so nothing is written that the profile does not read.
//!
//! - **Not accepted on hardware** (D100). The owner has no stock Smoothieware controller, so the
//!   dialect is written from the documentation alone and has no acceptance run (gcode.md §9);
//!   each file's header says so. Makera's branch is accepted on the owner's Makera Z1 Pro.
//! - **Preamble.** Listed and modal: G17, G20/G21, G90, G94, G54 (SMO). Not listed: G40, G49,
//!   G80, G90.1, G91.1, G61, G64 (SMO), and nothing says what the firmware does with a code it
//!   does not list. So the preamble is `G21`, `G17 G90 G94`, the WCS: G40 and G80 are left out
//!   (D102; the firmware documents neither cutter compensation nor canned cycles), as are G49
//!   and G91.1 ("where supported", architecture §6) and G61.
//! - **Arcs off** (D100): written as chords. The documented centre is incremental ("relative
//!   coordinates", SMO-G2), but the arc is cut as line segments within a configured accuracy
//!   no program shows, and no controller of the owner's runs this firmware to check either.
//! - **Program end** (D101): SMO documents M30 as "Delete file from SD card" and lists no M2,
//!   so a file writes no end word. The postamble still stops the spindle and the coolant and
//!   retracts in the WCS; the file ends there.
//! - **Comments.** "G Code comments begin at a semicolon" (SMO); parentheses are not mentioned,
//!   so comments are `;`.
//! - **Motion.** G0 and G1 are modal, G2 and G3 not, and a line under a modal code needs a
//!   leading space (SMO): the writer repeats the motion word on every line anyway (gcode.md §1).
//!   F is written on G1 lines only, where the profile reads it.
//! - **Spindle and coolant.** M3 with S, M5, M9 (SMO). M4, M7 and M8 are not listed: a
//!   counter-clockwise spindle or a coolant start is an error, never another word.
//! - **Tool changes.** M6 is not listed and T selects a printer's extruder (SMO): split files,
//!   no T and no M6.
//! - **Not written.** G28 (parks or homes by a setting), G30 (probes), G53 (acts on the next
//!   G0/G1), G92, G10: the safe subset never writes them (gcode.md §1).
//! - **grbl_mode.** The CNC build has `grbl_mode` on by default (SMO-GRBL), and in it `G4 P` is
//!   float seconds; outside it P is milliseconds (SMO). The spin-up dwell is written as `G4 P`,
//!   which the reader profile reads as seconds, so each file's header names the setting it relies
//!   on (`; Controller config: grbl_mode true`).
//! - **Lines.** No limit is documented; 70 characters is the safe-subset judgment of gcode.md §1.
//! - **Laser.** None: the documentation gives no laser mode a header could name.

use super::Comments;
use super::Decimals;
use super::Dialect;
use super::Supports;
use super::ToolChange;
use super::Units;

/// The table stock Smoothieware and Makera's branch share; each dialect changes what its
/// documentation or the owner's check says differs.
pub(crate) fn table() -> Dialect {
    Dialect {
        id: "smoothieware",
        units: Units::Mm,
        decimals: Decimals {
            mm: 3,
            inch: 4,
            deg: 3,
            feed_mm: 1,
            feed_inch: 2,
            feed_inverse: 3,
            rpm: 0,
            seconds: 3,
        },
        arcs: false,
        linearize_tol: super::LINEARIZE_TOL_MM,
        arc_segments: None,
        comments: Comments::Semicolon,
        max_line_len: 70,
        tool_change: ToolChange::SplitFiles,
        supports: Supports {
            g91_1: false,
            g49: false,
            g94: true,
            g40: false,
            g80: false,
            g61: false,
            m6: false,
            m7: false,
            m8: false,
            m4: false,
            m30: false,
        },
        laser: None,
        not_accepted: None,
        rotary: None,
        // `G4 P` is seconds only in grbl mode, milliseconds outside it (SMO): without it the
        // spin-up dwell would wait a thousandth of its time.
        config_note: Some("Controller config: grbl_mode true"),
    }
}

/// Stock Smoothieware V1, CNC build with `grbl_mode` on, from its documentation (D100).
pub fn smoothieware() -> Dialect {
    Dialect {
        not_accepted: Some("Not accepted on hardware: written from Smoothieware's docs, D100"),
        ..table()
    }
}
