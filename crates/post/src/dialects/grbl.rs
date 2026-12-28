//! GRBL 1.1.
//!
//! Source: GRBL v1.1 Commands and Interface wiki pages (gcode.md §8: GR-CMD, GR-IF). GR-CMD lists
//! G40, G49 (with G43.1), G80, G91.1, G93/G94, G17–G19, G20/G21, G54–G59, M0–M2, M30, M3–M5 and
//! M7–M9; GRBL rejects M6 and canned cycles with error 20 (gcode.md §2), so tool changes are
//! split files. GRBL's line limit is undocumented; 70 characters is the safe-subset judgment of
//! gcode.md §1.
//!
//! Laser mode. Source: GRBL v1.1 Laser Mode and Configuration wiki pages (GR-LASER, GR-CONF).
//! `$32=1` switches laser mode on ("Grbl will move continuously through consecutive G1, G2, or
//! G3 motion commands when programmed with a S spindle speed (laser power)") and must be
//! switched off again for milling; `$30` is the S value of full output. M4 is dynamic power:
//! "When not in motion, M4 dynamic mode turns off the laser"; M3 keeps it on at rest, so the
//! post never writes M3 for a laser. S may stand on a G1/G2/G3 line and S0 "will turn off the
//! laser" without stopping. G0 darkens the beam in laser mode, but only by configuration the
//! text does not show, so the post writes `S0` before every rapid itself (oracle.md §2b).

use super::Comments;
use super::Decimals;
use super::Dialect;
use super::LaserOutput;
use super::Supports;
use super::ToolChange;
use super::Units;

pub fn grbl_1_1() -> Dialect {
    Dialect {
        id: "grbl-1.1",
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
            // GRBL rejects G64 and G61 has no documented exact-path meaning there (D29).
            g61: false,
            m6: false,
            m7: true,
            m8: true,
            m4: true,
            m30: true,
        },
        laser: Some(LaserOutput {
            mode_setting: "$32=1",
            full_power_setting: "$30",
            s_decimals: 0,
        }),
        not_accepted: None,
        config_note: None,
        rotary: None,
    }
}
