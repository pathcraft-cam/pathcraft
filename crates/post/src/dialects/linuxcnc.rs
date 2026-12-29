//! LinuxCNC.
//!
//! Source: the LinuxCNC G-code and M-code documentation (gcode.md §8: LC-OV, LC-G, LC-M).
//! LC-G documents G17–G19, G20/G21, G90/G91, G90.1/G91.1 (incremental I/J/K offsets are the
//! default), G93–G95, G40, G43/G49, G54–G59.3, G61 as exact-path mode (G64 blends within a
//! tolerance set in the configuration), G80 and centre-format G2/G3 with a radius check of
//! "(.05 inch/.5 mm) OR ((.0005 inch/.005 mm) AND .1% of radius)"; LC-M documents M3–M5, M6,
//! M7–M9, M0/M1 and M2/M30; LC-OV documents `( )` and `;` comments. The preamble sets G61 so
//! the programmed path the oracle checks is the cut path (D29, gcode.md §1). Arcs are written in
//! the G17 plane with incremental I/J like every dialect with verified arcs (architecture §6).
//! Tool changes are split files, the safe-subset default (gcode.md §1): emitting `T… M6`, which
//! LinuxCNC supports, is not implemented yet. Lines stay within the safe subset's 70 characters
//! (LinuxCNC itself reads up to 256, gcode.md §3).
//!
//! Rotary words (M6.13), from gcode.md §2 item 15: A, B and C are angles in degrees whatever
//! G20/G21 say (LC-MC, LC-INI); a rotary axis is by default a "wrapped linear axis" whose
//! position grows without limit, so the word is the unwrapped angle (`Wrap::Continuous`, D66),
//! which holds only while the axis's `WRAPPED_ROTARY` is off, as each rotary file's header says;
//! G0 is coordinated motion at the rapid rate (LC-G); `G93` is documented (LC-G).

use super::Comments;
use super::Decimals;
use super::Dialect;
use super::RotaryOutput;
use super::Supports;
use super::ToolChange;
use super::Units;
use super::Wrap;

pub fn linuxcnc() -> Dialect {
    Dialect {
        id: "linuxcnc",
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
        arcs: true,
        linearize_tol: super::LINEARIZE_TOL_MM,
        arc_segments: None,
        comments: Comments::Paren,
        max_line_len: 70,
        tool_change: ToolChange::SplitFiles,
        supports: Supports {
            g91_1: true,
            g49: true,
            g94: true,
            g40: true,
            g80: true,
            g61: true,
            m6: true,
            m7: true,
            m8: true,
            m4: true,
            m30: true,
        },
        laser: None,
        not_accepted: None,
        config_note: None,
        rotary: Some(RotaryOutput {
            letters: &["A", "B", "C"],
            wrap: Wrap::Continuous,
            // G93 is documented (gcode.md §2 item 15, LC-G); it is enabled once M7.2 has run it
            // in LinuxCNC's simulator (roadmap M7.2, before M7.11 enables a dialect).
            inverse_time: false,
            config_note: "[AXIS_{axis}] WRAPPED_ROTARY = 0",
        }),
    }
}
