//! The demo tools of a fresh installation (D58): a tool library to try PathCraft with, every
//! tool and every preset marked as demo data (`demo: true`) to be checked against the tool
//! maker's figures before cutting. No number here comes from a tool or CAM vendor's library
//! (AGENTS.md rule 8); the presets are worked out from two public-domain US government
//! training manuals, and the test `demo_presets_follow_their_sources` (`tests/demo_tools.rs`)
//! works them out again from the sources' values below.
//!
//! Source: Department of the Army, *TC 9-524 Fundamentals of Machine Tools* (1996; approved
//! for public release, distribution unlimited; a US government work, public domain):
//! Table 8-1 (cutting speeds of high-speed steel milling cutters: end milling aluminum 400 to
//! 1,000 sfpm; footnote 2: "for carbide-tipped cutters, increase values by 100 percent"),
//! Table 8-3 (chip sizes per tooth: end mills in aluminum, carbide, 0.003 to 0.010 in), Table
//! 4-4 (high-speed twist drills: a 1/4-in drill in aluminum at 300 sfpm, 4,584 rpm, feed
//! 0.005 in per revolution) and the formulas of chapter 8 (RPM = CS × 4 / D, IPM = CPT × N ×
//! RPM). Department of the Navy, *NAVEDTRA 12204-A Machinery Repairman* (1993; distribution
//! statement A, approved for public release; a US government work, public domain): chapter 3,
//! machining plastics, its lathe operations ("for both thermosettings and thermoplastics, recommended cutting speeds are 200 to
//! 500 fpm with high-speed steel tools and 500 to 1,500 fpm with carbide-tipped tools"), Table
//! 7-3 (cutter speeds for cutters from 1/4 inch to 5 inches) and Table 7-4 (recommended chip
//! loads: end mills in plastic, 0.007 in).
//!
//! How each preset is worked out (`ATTRIBUTION.md`, "Data"), for a two-flute carbide end mill
//! of 6.35 mm (1/4 in), the smallest cutter the manuals' tables cover:
//!
//! * spindle speed n = Vc · 1000 / (π · D) with the low end of the source's cutting speed
//!   Vc (m/min = sfpm × 0.3048; for plastic the manual's turning speed, the only cutting
//!   speed it gives for plastics), raised to 8,000 rpm, the least speed of PathCraft's generic
//!   machines (`machines/`), where it falls below; the cutting speed that gives stays inside
//!   the source's range. Rounded down to a whole rpm. A ball or bull-nose end mill gets the
//!   flat one's preset: at a shallow depth it cuts on a smaller diameter, so the cutting speed
//!   there is lower than the one worked out for D.
//! * cut feed vf = n · z · fz with z = 2 flutes and the chip load fz (mm = in × 25.4): the low
//!   end of TC 9-524's range for aluminum (both manuals warn that small end mills take light
//!   feeds), NAVEDTRA 12204-A's value for plastic. Rounded down to a whole mm/min.
//! * plunge feed: the rate a high-speed twist drill of the same diameter advances, the
//!   drilling speed at the low end of the source's high-speed steel range times TC 9-524's
//!   feed per revolution for a 1/4-in drill (0.127 mm); an end mill entering axially is fed no
//!   faster than a drill. Rounded down to a whole mm/min.
//! * step down 0.25 × D and stepover 0.4 × D: the format's own defaults for an operation that
//!   leaves them empty (`strategy::facing::DEFAULT_STEP_DOWN`, [`crate::POCKET_STEPOVER`]),
//!   not a handbook figure.
//!
//! Left out: presets for the 3 mm end mill (the tables give end-mill chip loads without a
//! diameter, their speed tables start at 1/4 in, and both manuals warn that small end mills
//! need lighter feeds than the tables), presets for wood and MDF (no public-domain or openly
//! licensed table of chip loads for them was found) and a drill (the job format has no drill
//! cutter yet, roadmap M5). Tool dimensions (flute length, stickout, gauge length) are an
//! example of the tool, not a product's data: measure your own.
//!
//! A 90° V-bit, a 90° chamfer mill and a 30° engraver show the cone kinds, without presets
//! (the manuals give no chip loads for them). `engrave` cuts with the V-bit and the engraver;
//! no operation kind cuts with the chamfer mill yet (chamfering comes in roadmap M5), so every
//! operation refuses it. Their notes say so. Their angles and tips are common sizes, not a
//! product's data.

use crate::FeedPreset;
use crate::LibraryTool;
use crate::LibraryToolData;
use crate::Material;
use crate::TOOLS_SCHEMA;
use crate::ToolLibrary;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// What every demo tool and preset says about itself in the UI.
pub const DEMO_NOTE: &str = "demo values: check against your tool maker's figures";

/// The notes of a demo tool with presets.
const PRESET_NOTES: &str = "Demo tool (D58). Presets worked out from TC 9-524 Fundamentals of \
     Machine Tools (US Army, 1996) Tables 8-1, 8-3 and 4-4 for aluminium, and NAVEDTRA 12204-A \
     Machinery Repairman (US Navy, 1993) chapter 3 and Table 7-4 for acrylic; both public \
     domain. Demo values: check against your tool maker's figures. Measure the tool's lengths.";

/// The aluminium preset of a 6.35 mm two-flute carbide end mill (module note).
fn aluminium() -> FeedPreset {
    FeedPreset {
        material: Some(Material::Aluminium),
        // 800 sfpm (TC 9-524 Table 8-1, carbide: 2 × 400) = 243.84 m/min; 243840 / (π · 6.35).
        rpm: 12223.0,
        // 12223 × 2 × 0.0762 mm (0.003 in, TC 9-524 Table 8-3, carbide end mills in aluminum).
        cut: 1862.0,
        // 300 sfpm (Table 4-4) → 4583.7 rpm for 1/4 in, × 0.127 mm (0.005 in) per revolution.
        plunge: 582.0,
        step_down: 1.5875,
        step_over: 2.54,
        demo: true,
    }
}

/// The acrylic preset of a 6.35 mm two-flute carbide end mill (module note).
fn acrylic() -> FeedPreset {
    FeedPreset {
        material: Some(Material::Plastic {
            kind: Some("acrylic".to_owned()),
        }),
        // 500 fpm (NAVEDTRA 12204-A, plastics, carbide) gives 7639 rpm, raised to 8000 rpm:
        // 159.6 m/min = 523.6 fpm, inside 500 to 1,500.
        rpm: 8000.0,
        // 8000 × 2 × 0.1778 mm (0.007 in, NAVEDTRA 12204-A Table 7-4, end mills in plastic).
        cut: 2844.0,
        // 200 fpm (plastics, high-speed steel) → 3055.8 rpm for 1/4 in, × 0.127 mm per rev.
        plunge: 388.0,
        step_down: 1.5875,
        step_over: 2.54,
        demo: true,
    }
}

/// The notes of the demo V-bit and engraver (module note).
const ENGRAVING_NOTES: &str = "Demo tool (D58) without feed presets, for engraving: the line \
     it cuts is as wide as the cone is at the depth of the cut. Measure the tool's angle, tip \
     and lengths.";
/// The notes of the demo chamfer mill (module note).
const CHAMFER_NOTES: &str = "Demo tool (D58) without feed presets, for the chamfering \
     operation of roadmap M5: until it comes, every operation refuses it. Measure the tool's \
     angle, tip and lengths.";

fn tool(number: u32, name: &str, cutter: Cutter, shank: f64, lengths: [f64; 3]) -> Tool {
    let [flute_length, stickout, gauge_length] = lengths;
    Tool {
        number,
        name: name.to_owned(),
        cutter,
        measured_d: None,
        flute_length,
        shank_d: shank,
        stickout,
        gauge_length,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: Vec::new(),
    }
}

/// The demo tool library of a fresh installation: a 3 mm flat end mill without presets; a
/// flat, a ball and a bull-nose (corner radius 1 mm) end mill of 6.35 mm (1/4 in) with presets
/// for aluminium and acrylic; and a V-bit and an engraver (for engraving) and a chamfer mill
/// (which no operation takes yet) without presets. Every tool and preset is marked demo data.
pub fn demo_library() -> ToolLibrary {
    const D: f64 = 6.35;
    let quarter = [19.0, 30.0, 70.0];
    let with_presets = |id: &str, t: Tool| LibraryTool {
        id: id.to_owned(),
        tool: LibraryToolData::from_tool(t),
        presets: vec![aluminium(), acrylic()],
        demo: true,
        notes: PRESET_NOTES.to_owned(),
        group: None,
    };
    let cone = |id: &str, t: Tool| LibraryTool {
        id: id.to_owned(),
        presets: Vec::new(),
        demo: true,
        notes: if matches!(t.cutter, Cutter::Chamfer { .. }) {
            CHAMFER_NOTES
        } else {
            ENGRAVING_NOTES
        }
        .to_owned(),
        tool: LibraryToolData::from_tool(t),
        group: None,
    };
    ToolLibrary {
        json_schema: None,
        schema: TOOLS_SCHEMA.to_owned(),
        name: None,
        tools: vec![
            LibraryTool {
                id: "flat3".to_owned(),
                tool: LibraryToolData::from_tool(tool(
                    1,
                    "3 mm flat end mill, 2 flutes (demo)",
                    Cutter::Flat { d: 3.0 },
                    3.0,
                    [12.0, 20.0, 60.0],
                )),
                presets: Vec::new(),
                demo: true,
                notes: "Demo tool (D58) without feed presets: the public tables PathCraft's \
                        demo presets come from cover end mills from 1/4 in and warn that small \
                        end mills need lighter feeds. Take this tool's feeds from its maker. \
                        Measure the tool's lengths."
                    .to_owned(),
                group: None,
            },
            with_presets(
                "flat6.35",
                tool(
                    2,
                    "6.35 mm (1/4 in) flat end mill, 2 flutes (demo)",
                    Cutter::Flat { d: D },
                    D,
                    quarter,
                ),
            ),
            with_presets(
                "ball6.35",
                tool(
                    3,
                    "6.35 mm (1/4 in) ball end mill, 2 flutes (demo)",
                    Cutter::Ball { d: D },
                    D,
                    quarter,
                ),
            ),
            with_presets(
                "bull6.35r1",
                tool(
                    4,
                    "6.35 mm (1/4 in) bull-nose end mill R1, 2 flutes (demo)",
                    Cutter::Bull { d: D, r: 1.0 },
                    D,
                    quarter,
                ),
            ),
            cone(
                "vbit90",
                tool(
                    5,
                    "90° V-bit, 6.35 mm (1/4 in), 2 flutes (demo)",
                    Cutter::Vbit {
                        d: D,
                        angle: 90.0,
                        tip_d: 0.0,
                    },
                    D,
                    [4.0, 20.0, 60.0],
                ),
            ),
            cone(
                "chamfer90",
                Tool {
                    // A chamfer mill with a tip flat does not plunge.
                    center_cutting: false,
                    ..tool(
                        6,
                        "90° chamfer mill, 12.7 mm (1/2 in), tip 1 mm, 2 flutes (demo)",
                        Cutter::Chamfer {
                            d: 12.7,
                            angle: 90.0,
                            tip_d: 1.0,
                        },
                        D,
                        [7.0, 25.0, 65.0],
                    )
                },
            ),
            cone(
                "engraver30",
                Tool {
                    flutes: 1,
                    ..tool(
                        7,
                        "30° engraver, tip 0.2 mm, 3.175 mm (1/8 in), 1 flute (demo)",
                        Cutter::Engraver {
                            d: 3.175,
                            angle: 30.0,
                            tip_flat: 0.2,
                        },
                        3.175,
                        [6.0, 20.0, 60.0],
                    )
                },
            ),
        ],
        lasers: Vec::new(),
    }
}
