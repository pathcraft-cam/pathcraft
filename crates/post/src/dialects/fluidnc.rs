//! FluidNC.
//!
//! Source: the FluidNC wiki, read 2026-12-08 (gcode.md §8: FNC-G Supported Gcodes, FNC-CFG Top
//! Level Keys, FNC-SP Spindles), and the Supported GCodes page of the Grbl_Esp32 wiki (ESP32),
//! the firmware FluidNC grew out of. gcode.md §2 items 12 and 13 hold the facts; the oracle
//! reads this dialect's files with `gcode::Profile::fluidnc`, so nothing is written that the
//! profile does not read.
//!
//! - **Preamble.** FluidNC starts in millimetres and G54, and FNC-G advises a first line that
//!   resets the modal values (`G0 G54 G17 G21 G90 G94`); the preamble sets each of them. FNC-G
//!   documents G40 and G49. G80 and G91.1 are listed by ESP32; FNC-G names the modal group "Arc
//!   IJK Distance Mode" without its members, so G91.1 is written (the mandatory preamble states
//!   the I/J mode) and G90.1 never is. G61 and G64 are not documented and not written;
//!   `junction_deviation_mm` "is used by the planner to calculate cornering speeds" (FNC-CFG).
//! - **Arcs.** Centre format with I and J, in the G17 plane, as every dialect with verified
//!   arcs writes them (architecture §6); a helix has a Z word. The documented P word (turns) is
//!   not written: the post splits every arc into pieces of at most a quarter turn. FluidNC cuts
//!   an arc as line segments that follow it within `arc_tolerance_mm` (0.001 to 1.0, default
//!   0.002; FNC-CFG), a value of the controller's configuration that no program shows. So the
//!   machine definition states it (`controller.arc_tolerance_mm`, D94): without it, or with a
//!   value outside the documented range, the post writes nothing, and each file's header names
//!   the value the program was checked for.
//! - **Comments.** `( )` and `;` are both documented; `( )` is written. A comment that starts
//!   with `MSG` is echoed to the console, which is harmless; the header comments do not.
//! - **Spindle and coolant.** M3, M4, M5 with S, M7, M8, M9 (FNC-G). M4 is accepted only with a
//!   direction pin (FNC-SP), which the machine's `spindle.directions` says.
//! - **Tool changes.** FluidNC documents `T… M6`, and M6 sets S to 0 when T changes within the
//!   spindle's range of tool numbers (FNC-SP), so a spindle start after M6 needs M3 or M4 with
//!   an S word again. The post writes split files only (gcode.md §1): every file starts its
//!   spindle with `M3 S…` itself, and no M6 is written. `supports.m6` records that the
//!   controller has M6 for the day the post writes it.
//! - **Laser.** A FluidNC laser is a spindle type of the configuration with no setting a header
//!   could name, and the oracle has no FluidNC laser profile: laser work is refused.
//! - **Lines.** The longest accepted line is not documented; 70 characters is the safe-subset
//!   judgment of gcode.md §1, as for GRBL.

use super::ArcSegments;
use super::Comments;
use super::Decimals;
use super::Dialect;
use super::Supports;
use super::ToolChange;
use super::Units;

pub fn fluidnc() -> Dialect {
    Dialect {
        id: "fluidnc",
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
        arc_segments: Some(ArcSegments {
            setting: "arc_tolerance_mm",
            min_mm: 0.001,
            max_mm: 1.0,
            default_mm: 0.002,
        }),
        comments: Comments::Paren,
        max_line_len: 70,
        tool_change: ToolChange::SplitFiles,
        supports: Supports {
            g91_1: true,
            g49: true,
            g94: true,
            g40: true,
            g80: true,
            // Not documented by FluidNC (FNC-G); ESP32 lists G61 without a meaning.
            g61: false,
            m6: true,
            m7: true,
            m8: true,
            m4: true,
            m30: true,
        },
        laser: None,
        not_accepted: None,
        config_note: None,
        rotary: None,
    }
}
