//! GRBL 1.1.
//!
//! Source: GRBL v1.1 Commands and Interface wiki pages (gcode.md §8: GR-CMD, GR-IF). GR-CMD lists
//! G40, G49 (with G43.1), G80, G91.1, G93/G94, G17–G19, G20/G21, G54–G59, M0–M2, M30, M3–M5 and
//! M7–M9; GRBL rejects M6 and canned cycles with error 20 (gcode.md §2), so tool changes are
//! split files. GRBL's line limit is undocumented; 70 characters is the safe-subset judgment of
//! gcode.md §1.

use super::Comments;
use super::Decimals;
use super::Dialect;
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
            rpm: 0,
            seconds: 3,
        },
        arcs: true,
        comments: Comments::Paren,
        max_line_len: 70,
        tool_change: ToolChange::SplitFiles,
        supports: Supports {
            g91_1: true,
            g49: true,
            // GRBL rejects G64 and G61 has no documented exact-path meaning there (D29).
            g61: false,
            m6: false,
            m7: true,
            m8: true,
        },
    }
}
