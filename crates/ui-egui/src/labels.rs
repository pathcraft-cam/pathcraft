//! Choices in words (M2b.15): a label table for every enum of the job format that the editors
//! and lists show, so a choice reads "Stock corner" or "Raster finishing", not `stock_corner` or
//! `dropcutter` (review findings E1, E8, T1).
//!
//! Display only: a form still writes the format's own value (`stock_corner`, `min`), commands
//! and their logs carry it, and a value no table knows is shown as it is, never dropped. Each
//! table names the `$defs` entry of the job schema (`schemas/pathcraft.job-1.json`) it covers,
//! and a test walks that entry's variants and fails on one without a label, so a variant added
//! to the format never shows raw.
//!
//! The tool axis is shown in words by [`tool_axis`]: "Vertical (+Z)" for the fixed axis
//! `[0, 0, 1]`, any other axis named as its vector; nothing here assumes +Z (AGENTS.md rule 7).

use crate::status_bar::mm;
use serde_json::Value;

/// The words for the values of one enum of the job format.
#[derive(Debug)]
pub(crate) struct Table {
    /// The `$defs` entry of the job schema whose variants the table names.
    #[cfg_attr(not(test), allow(dead_code))]
    pub def: &'static str,
    /// (the format's value, the words shown for it).
    pub rows: &'static [(&'static str, &'static str)],
}

impl Table {
    /// The words for `value`, if the table has them.
    pub fn get(&self, value: &str) -> Option<&'static str> {
        self.rows.iter().find(|(v, _)| *v == value).map(|(_, l)| *l)
    }

    /// The words for `value`, or the value itself where the table has none (a value from a
    /// newer file: shown, never hidden).
    pub fn text<'a>(&self, value: &'a str) -> &'a str {
        self.get(value).unwrap_or(value)
    }
}

/// Operation kinds, as the ribbon's Add buttons name them.
pub(crate) const OP_KIND: Table = Table {
    def: "OpKind",
    rows: &[
        ("facing", "Facing"),
        ("profile", "Profile"),
        ("pocket", "Pocket"),
        ("adaptive", "Adaptive clearing"),
        ("chamfer", "Chamfer"),
        ("drill", "Drill"),
        ("engrave", "Engraving"),
        ("laser_line", "Laser line"),
        ("laser_fill", "Laser fill"),
        ("thread", "Thread milling"),
        ("vcarve", "V-carving"),
        ("zlevel", "Z-level roughing"),
        ("dropcutter", "Raster finishing"),
        ("waterline", "Waterline"),
        ("rotary_rough", "Rotary roughing"),
        ("rotary_finish", "Rotary finishing"),
    ],
};

/// The coordinate origin's kinds.
pub(crate) const ORIGIN: Table = Table {
    def: "WcsOrigin",
    rows: &[
        ("stock_corner", "Stock corner"),
        ("stock_top_center", "Stock top centre"),
        ("part_point", "Point on a part"),
        ("explicit", "Point in the job frame"),
    ],
};

/// A stock corner's X side, seen from the front of the machine.
pub(crate) const CORNER_X: Table = Table {
    def: "Side",
    rows: &[("min", "left"), ("max", "right")],
};

/// A stock corner's Y side, seen from the front of the machine.
pub(crate) const CORNER_Y: Table = Table {
    def: "Side",
    rows: &[("min", "front"), ("max", "back")],
};

/// A stock corner's face.
pub(crate) const CORNER_Z: Table = Table {
    def: "Face",
    rows: &[("top", "top"), ("bottom", "bottom")],
};

/// The frame a fixture is given in (M2l.6).
pub(crate) const FIXTURE_FRAME: Table = Table {
    def: "FixtureFrame",
    rows: &[
        ("workpiece", "Workpiece: moves with the part (default)"),
        ("machine", "Machine: stays on the table"),
    ],
};

/// The controller's work offsets.
pub(crate) const REGISTER: Table = Table {
    def: "WcsRegister",
    rows: &[
        ("G54", "G54 (default)"),
        ("G55", "G55"),
        ("G56", "G56"),
        ("G57", "G57"),
        ("G58", "G58"),
        ("G59", "G59"),
    ],
};

/// Facing's and raster finishing's patterns.
pub(crate) const PASS_PATTERN: Table = Table {
    def: "FacingPattern",
    rows: &[("zigzag", "Zigzag"), ("one_way", "One way")],
};

/// The pocket's and Z-level roughing's patterns.
pub(crate) const AREA_PATTERN: Table = Table {
    def: "PocketPattern",
    rows: &[("offset", "Offset rings"), ("zigzag", "Zigzag")],
};

/// The cut direction.
pub(crate) const DIRECTION: Table = Table {
    def: "CutDirection",
    rows: &[("climb", "Climb"), ("conventional", "Conventional")],
};

/// The order of a waterline's loops (M2h.14).
pub(crate) const WATERLINE_ORDER: Table = Table {
    def: "WaterlineOrder",
    rows: &[("level", "Level by level"), ("region", "Region by region")],
};

/// The side a profile cuts on.
pub(crate) const PROFILE_SIDE: Table = Table {
    def: "ProfileSide",
    rows: &[
        ("outside", "Outside"),
        ("inside", "Inside"),
        ("on", "On the line"),
    ],
};

/// The section of a profile's tabs (D149).
pub(crate) const TAB_SHAPE: Table = Table {
    def: "TabShape",
    rows: &[("rect", "Rectangle"), ("triangle", "Triangle")],
};

/// The side a chamfer's tool runs on.
pub(crate) const CHAMFER_SIDE: Table = Table {
    def: "ChamferSide",
    rows: &[("outside", "Outside"), ("inside", "Inside")],
};

/// Where a thread is cut (M5.44): in a hole or on a boss.
pub(crate) const THREAD_SIDE: Table = Table {
    def: "ThreadSide",
    rows: &[
        ("internal", "Internal (a tapped hole)"),
        ("external", "External (a boss)"),
    ],
};

/// Which way a thread turns.
pub(crate) const THREAD_HAND: Table = Table {
    def: "ThreadHand",
    rows: &[("right", "Right-hand"), ("left", "Left-hand")],
};

/// The drill cycles, with the G-code cycle each one's moves follow.
pub(crate) const CYCLE: Table = Table {
    def: "DrillKind",
    rows: &[
        ("simple", "Simple (G81)"),
        ("dwell", "Dwell (G82)"),
        ("peck", "Peck (G83)"),
    ],
};

/// How the tool goes down into material.
pub(crate) const ENTRY: Table = Table {
    def: "Entry",
    rows: &[("plunge", "Plunge"), ("ramp", "Ramp"), ("helix", "Helix")],
};

/// Lead-in and lead-out moves.
pub(crate) const LEAD: Table = Table {
    def: "Lead",
    rows: &[("arc", "Arc"), ("line", "Line")],
};

/// How the tool moves between cuts.
pub(crate) const RETRACT: Table = Table {
    def: "Retract",
    rows: &[
        ("full", "Full (to the safe height)"),
        ("minimum", "Minimum"),
        ("keep_down", "Keep down"),
    ],
};

/// What of a part an operation works on.
pub(crate) const SELECTION: Table = Table {
    def: "Selection",
    rows: &[
        ("all", "All of the part"),
        ("faces", "Faces"),
        ("edges", "Edges"),
        ("curves", "Contours"),
        ("regions", "Regions"),
    ],
};

/// Stock and feed preset materials.
pub(crate) const MATERIAL: Table = Table {
    def: "Material",
    rows: &[
        ("aluminium", "Aluminium"),
        ("plastic", "Plastic"),
        ("wood", "Wood"),
        ("pcb", "Circuit board (PCB)"),
        ("other", "Other"),
    ],
};

/// The stock's shapes.
pub(crate) const STOCK_SHAPE: Table = Table {
    def: "StockShape",
    rows: &[
        ("box", "Size"),
        ("from_part", "Part plus margins"),
        ("cylinder", "Cylinder"),
        ("from_mesh", "From a mesh"),
    ],
};

/// What holds the part.
pub(crate) const WORKHOLDING: Table = Table {
    def: "Workholding",
    rows: &[("table", "On the table"), ("rotary", "On a rotary axis")],
};

/// The clearance surface's shapes.
pub(crate) const CLEARANCE: Table = Table {
    def: "Clearance",
    rows: &[
        ("plane", "Plane (safe height)"),
        ("cylinder", "Cylinder (about the rotary axis)"),
    ],
};

/// The cutter shapes.
pub(crate) const CUTTER: Table = Table {
    def: "Cutter",
    rows: &[
        ("flat", "Flat end mill"),
        ("ball", "Ball end mill"),
        ("bull", "Bull-nose end mill"),
        ("vbit", "V-bit"),
        ("chamfer", "Chamfer mill"),
        ("engraver", "Engraver"),
        ("thread_mill", "Thread mill"),
        ("drill", "Drill"),
    ],
};

/// The units of a part's file.
pub(crate) const UNITS: Table = Table {
    def: "Units",
    rows: &[("mm", "Millimetres (mm)"), ("inch", "Inches")],
};

/// The part file formats.
pub(crate) const PART_FORMAT: Table = Table {
    def: "PartFormat",
    rows: &[
        ("stl", "STL mesh"),
        ("3mf", "3MF mesh"),
        ("step", "STEP model"),
        ("dxf", "DXF drawing"),
        ("svg", "SVG drawing"),
    ],
};

/// How an operation's tool axis is chosen; [`tool_axis`] adds the details.
pub(crate) const TOOL_AXIS: Table = Table {
    def: "ToolAxis",
    rows: &[
        ("fixed", "Fixed"),
        ("indexed", "Indexed"),
        ("wrapped", "Wrapped"),
        ("simultaneous", "Simultaneous"),
    ],
};

/// How a machine's controller runs its spindle (M2n.1).
pub(crate) const SPINDLE_CONTROL: Table = Table {
    def: "SpindleControl",
    rows: &[
        ("pwm", "Speed set by the program"),
        ("on_off", "Switched by the program, speed set by hand"),
        ("manual", "Started and set by hand"),
    ],
};

/// The ways a machine's spindle turns.
pub(crate) const SPINDLE_DIR: Table = Table {
    def: "SpindleDir",
    rows: &[("cw", "clockwise (M3)"), ("ccw", "counterclockwise (M4)")],
};

/// Who changes a machine's tools.
pub(crate) const TOOL_CHANGE: Table = Table {
    def: "ToolChangeKind",
    rows: &[("manual", "By hand"), ("automatic", "Automatic changer")],
};

/// What a program does at a tool change.
pub(crate) const TOOL_CHANGE_PROCEDURE: Table = Table {
    def: "ToolChangeProcedure",
    rows: &[
        ("split_files", "One file per tool"),
        ("m6", "M6"),
        ("m6_then_probe", "M6, then probe the tool"),
        ("pause_m0", "Pause (M0)"),
    ],
};

/// Every table, for the test that each covers its enum.
#[cfg(test)]
pub(crate) const ALL: &[&Table] = &[
    &OP_KIND,
    &ORIGIN,
    &CORNER_X,
    &CORNER_Y,
    &CORNER_Z,
    &REGISTER,
    &PASS_PATTERN,
    &AREA_PATTERN,
    &DIRECTION,
    &WATERLINE_ORDER,
    &PROFILE_SIDE,
    &TAB_SHAPE,
    &CHAMFER_SIDE,
    &THREAD_SIDE,
    &THREAD_HAND,
    &CYCLE,
    &ENTRY,
    &LEAD,
    &RETRACT,
    &SELECTION,
    &MATERIAL,
    &STOCK_SHAPE,
    &WORKHOLDING,
    &CLEARANCE,
    &CUTTER,
    &UNITS,
    &PART_FORMAT,
    &TOOL_AXIS,
    &SPINDLE_CONTROL,
    &SPINDLE_DIR,
    &TOOL_CHANGE,
    &TOOL_CHANGE_PROCEDURE,
];

/// An operation kind in words: `dropcutter` is "Raster finishing".
pub(crate) fn op_kind(kind: &str) -> String {
    match OP_KIND.get(kind) {
        Some(l) => l.to_owned(),
        None if kind.is_empty() => "Operation".to_owned(),
        None => kind.to_owned(),
    }
}

/// An operation as lists, headings and picks name it: its id and its kind in words
/// (`finish · Raster finishing`).
pub(crate) fn op_name(id: &str, kind: &str) -> String {
    format!("{id} · {}", op_kind(kind))
}

/// The slope range a drop-cutter or waterline operation `op` is limited to (D53, M2g.8), in
/// words: "steeper than 45°" (only a least slope), "flatter than 45°" (only a greatest),
/// "slopes 30° to 60°" (both). `None` for an operation without a slope limit, or with one that
/// leaves the whole range from 0° to 90°, and for the other kinds. The job tree's row, the
/// operation's inspector and the 3D view's legend show it, so that two operations splitting a
/// part by slope read apart. A value that is not a number is shown as it is, never dropped
/// (the validator reports it).
pub(crate) fn slope_range(op: &Value) -> Option<String> {
    let slope = ["dropcutter", "waterline"]
        .iter()
        .find_map(|k| op["kind"].get(*k))
        .and_then(|k| k.get("slope"))
        .filter(|s| s.is_object())?;
    let end = |name: &str, unset: f64| -> Option<String> {
        let v = slope.get(name).filter(|v| !v.is_null())?;
        match v.as_f64() {
            Some(d) if d == unset => None,
            Some(d) => Some(format!("{d}°")),
            None => Some(v.to_string()),
        }
    };
    match (end("min_deg", 0.0), end("max_deg", 90.0)) {
        (Some(lo), Some(hi)) => Some(format!("slopes {lo} to {hi}")),
        (Some(lo), None) => Some(format!("steeper than {lo}")),
        (None, Some(hi)) => Some(format!("flatter than {hi}")),
        (None, None) => None,
    }
}

/// Contour `index` (a `geometry.select.curves` index, from 0) as the UI numbers it, from 1.
pub(crate) fn contour_number(index: usize) -> usize {
    index.saturating_add(1)
}

/// Contour indices as the UI lists them, numbered from 1: `1, 4, 5`.
pub(crate) fn contour_list(indices: &[usize]) -> String {
    indices
        .iter()
        .map(|&i| contour_number(i).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// "Contour 1" or "Contours 1, 4, 5".
pub(crate) fn contours(indices: &[usize]) -> String {
    match indices {
        [one] => format!("Contour {}", contour_number(*one)),
        _ => format!("Contours {}", contour_list(indices)),
    }
}

/// Most numbers an editor's summary of chosen contours or regions lists (M2d.1); more are only
/// counted.
pub(crate) const LISTED: usize = 8;

/// What an operation's editor shows of its chosen contours (or regions) in place of a typed
/// list (M2d.1), from the numbers as the editor shows them (from 1, `"1, 2, 5"`): "No contours",
/// "1 contour: 3", "3 contours: 1, 2, 5", and past [`LISTED`] numbers the count alone, "24
/// contours". Text that does not read as whole numbers (a value of a job file the format does
/// not allow) is shown as it is.
pub(crate) fn chosen_summary(text: &str, one: &str, many: &str) -> String {
    let parts: Vec<&str> = text.split([',', ' ']).filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| p.parse::<u64>().is_err()) {
        return format!("{}: {}", capitalised(many), text.trim());
    }
    match parts.len() {
        0 => format!("No {many}"),
        1 => format!("1 {one}: {}", parts.join(", ")),
        n if n <= LISTED => format!("{n} {many}: {}", parts.join(", ")),
        n => format!("{n} {many}"),
    }
}

/// `contours` gives "Contours".
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|first| first.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// A unit direction along a coordinate axis in words, if `v` is one: `+Z`, `−X`.
fn axis_word(v: [f64; 3]) -> Option<String> {
    const EPS: f64 = 1e-9;
    let names = ["X", "Y", "Z"];
    let mut found = None;
    for (i, &c) in v.iter().enumerate() {
        if (c.abs() - 1.0).abs() <= EPS {
            if found.is_some() {
                return None;
            }
            found = Some((i, c > 0.0));
        } else if c.abs() > EPS {
            return None;
        }
    }
    let (i, plus) = found?;
    let name = names.get(i)?;
    Some(format!("{}{name}", if plus { "+" } else { "−" }))
}

/// An operation's tool axis in words, display only: "Vertical (+Z)" for the fixed axis
/// `[0, 0, 1]`, "Horizontal (+X)" for one along X or Y, "Pointing down (−Z)", another fixed
/// axis as its vector; indexed, wrapped and simultaneous axes with what they name. An absent
/// axis is the format's default, the fixed +Z (architecture §3). A value that is none of these
/// is shown as its JSON, never hidden.
pub(crate) fn tool_axis(axis: Option<&Value>) -> String {
    let Some(axis) = axis.filter(|a| !a.is_null()) else {
        return "Vertical (+Z), the default".to_owned();
    };
    let raw = || serde_json::to_string(axis).unwrap_or_default();
    let Some((name, body)) = axis.as_object().and_then(|m| m.iter().next()) else {
        return raw();
    };
    match name.as_str() {
        "fixed" => {
            let v: Option<Vec<f64>> = body
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_f64).collect());
            let Some([x, y, z]) = v.and_then(|v| <[f64; 3]>::try_from(v).ok()) else {
                return raw();
            };
            match axis_word([x, y, z]) {
                Some(w) if w == "+Z" => "Vertical (+Z)".to_owned(),
                Some(w) if w == "−Z" => "Pointing down (−Z)".to_owned(),
                Some(w) => format!("Horizontal ({w})"),
                None => format!("Tilted along ({}, {}, {})", mm(x), mm(y), mm(z)),
            }
        }
        "indexed" => {
            let joints: Vec<String> = body["joints"]
                .as_object()
                .map(|j| {
                    j.iter()
                        .map(|(k, v)| match v.as_f64() {
                            Some(d) => format!("{k} {}°", mm(d)),
                            None => k.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            format!("{}: {}", TOOL_AXIS.text(name), joints.join(", "))
        }
        "wrapped" => format!(
            "{} around joint {}",
            TOOL_AXIS.text(name),
            body["joint"].as_str().unwrap_or("?")
        ),
        "simultaneous" => format!(
            "{} ({})",
            TOOL_AXIS.text(name),
            body["policy"].as_str().unwrap_or("no policy")
        ),
        _ => raw(),
    }
}

/// A stock corner in words: "top front left corner".
pub(crate) fn corner(x: &str, y: &str, z: &str) -> String {
    format!(
        "{} {} {} corner",
        CORNER_Z.text(z),
        CORNER_Y.text(y),
        CORNER_X.text(x)
    )
}

/// A part's file as lists show it: its file name, the whole path in the tooltip.
pub(crate) fn file_name(path: &str) -> &str {
    crate::files::file_name(path)
}

#[cfg(test)]
mod tests;
