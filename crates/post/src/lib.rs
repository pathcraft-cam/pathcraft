//! Dialect-driven post processors (architecture §6).
//!
//! One generic RS-274 writer, configured by a `Dialect` value. Positions go through the machine's
//! kinematic chain (`kin::ik`) to joint values before they become words. The writer always emits
//! the mandatory preamble, starts with a retract along Z, writes one motion word per line, and
//! ends with the postamble (spindle off, coolant off, `G0 Z<safe_z>` in the WCS, `M30`; D26).
//! Anything it cannot express is an error with the operation and IR index, never an omission.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

pub mod dialects;
mod fmt;

pub use dialects::Dialect;
pub use fmt::fmt_fixed;
pub use fmt::rounded;

use dialects::Comments;
use dialects::ToolChange;
use dialects::Units;
use pathcraft_geom::Pose;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Machine;
use pathcraft_job::SpindleDir as MachineSpindleDir;
use pathcraft_job::ToolChangeProcedure;
use pathcraft_job::WcsRegister;
use pathcraft_kin::Joints;
use std::collections::BTreeMap;

pub mod code {
    pub const UNSUPPORTED: &str = "unsupported";
    pub const UNSUPPORTED_AXIS_MODE: &str = "unsupported_axis_mode";
    pub const FEED_LIMIT: &str = "feed_limit";
    pub const RPM_LIMIT: &str = "rpm_limit";
    pub const ENVELOPE: &str = "envelope";
    pub const INVALID_IR: &str = "invalid_ir";
    pub const LINE_TOO_LONG: &str = "line_too_long";
    pub const MACHINE: &str = "machine";
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostError {
    pub code: &'static str,
    /// The operation, block and item the error belongs to, when it belongs to one.
    pub op_id: Option<String>,
    pub block: Option<usize>,
    pub item: Option<usize>,
    pub message: String,
}

impl std::fmt::Display for PostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.op_id, self.block, self.item) {
            (Some(op), Some(b), Some(i)) => write!(
                f,
                "{} in operation {op} (block {b}, item {i}): {}",
                self.code, self.message
            ),
            _ => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for PostError {}

fn err(code: &'static str, message: impl Into<String>) -> PostError {
    PostError {
        code,
        op_id: None,
        block: None,
        item: None,
        message: message.into(),
    }
}

/// What the post needs besides the program.
pub struct PostInput<'a> {
    pub program: &'a Program,
    /// The setup's start pose on its clearance surface (architecture §4).
    pub start: Pose,
    /// The retract height of the postamble, in the workpiece frame.
    pub safe_z: f64,
    pub machine: &'a Machine,
    pub dialect: &'a Dialect,
    pub wcs: WcsRegister,
    /// For the header comment.
    pub job_name: &'a str,
    /// Tool names by T number, for the header comment.
    pub tool_names: &'a BTreeMap<u32, String>,
}

/// One output file: with split-file tool changes, one per tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedFile {
    pub tool: u32,
    pub text: String,
}

struct Writer<'a> {
    d: &'a Dialect,
    lines: Vec<String>,
    /// The last value written per axis letter and for F, as formatted.
    last: BTreeMap<char, String>,
    feed: Option<String>,
}

impl Writer<'_> {
    fn line(&mut self, s: String) -> Result<(), PostError> {
        if s.len() > self.d.max_line_len {
            return Err(err(
                code::LINE_TOO_LONG,
                format!("`{s}` is longer than {} characters", self.d.max_line_len),
            ));
        }
        self.lines.push(s);
        Ok(())
    }

    fn comment(&mut self, text: &str) -> Result<(), PostError> {
        let room = self.d.max_line_len.saturating_sub(2);
        let clean: String = text
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() || c == ' ' {
                    if matches!(c, '(' | ')' | ';') { '_' } else { c }
                } else {
                    '_'
                }
            })
            .take(room)
            .collect();
        match self.d.comments {
            Comments::Paren => self.line(format!("({clean})")),
            Comments::Semicolon => self.line(format!(
                "; {}",
                clean
                    .chars()
                    .take(room.saturating_sub(1))
                    .collect::<String>()
            )),
            Comments::None => Ok(()),
        }
    }

    fn scale(&self) -> (f64, usize, usize) {
        match self.d.units {
            Units::Mm => (1.0, self.d.decimals.mm, self.d.decimals.feed_mm),
            Units::Inch => (1.0 / 25.4, self.d.decimals.inch, self.d.decimals.feed_inch),
        }
    }

    /// Axis words that differ from the last ones written; `force` writes them anyway.
    fn axes(&mut self, values: &[(char, f64)], force: bool) -> Result<String, PostError> {
        let (k, dec, _) = self.scale();
        let mut out = String::new();
        for &(letter, v) in values {
            let s = fmt_fixed(v * k, dec)
                .ok_or_else(|| err(code::INVALID_IR, format!("{letter} is not finite")))?;
            if force || self.last.get(&letter) != Some(&s) {
                out.push_str(&format!(" {letter}{s}"));
                self.last.insert(letter, s);
            }
        }
        Ok(out)
    }

    fn preamble(&mut self, wcs: WcsRegister) -> Result<(), PostError> {
        // Mandatory, in this order (architecture §6, golden rule 1).
        self.line(match self.d.units {
            Units::Mm => "G21".to_owned(),
            Units::Inch => "G20".to_owned(),
        })?;
        let mut modes = "G17 G90".to_owned();
        if self.d.supports.g91_1 {
            modes.push_str(" G91.1");
        }
        modes.push_str(" G94");
        self.line(modes)?;
        let mut cancel = "G40 G80".to_owned();
        if self.d.supports.g49 {
            cancel.push_str(" G49");
        }
        self.line(cancel)?;
        self.line(format!("{wcs:?}"))
    }
}

/// Posts `input.program`. Returns one file per tool for split-file tool changes.
pub fn post(input: &PostInput<'_>) -> Result<Vec<PostedFile>, PostError> {
    let d = input.dialect;
    let m = input.machine;
    pathcraft_ir::validate(input.program, input.start).map_err(|errs| {
        let e = errs.into_iter().next();
        PostError {
            code: e.as_ref().map_or(code::INVALID_IR, |e| e.code),
            op_id: e.as_ref().map(|e| e.op_id.clone()),
            block: e.as_ref().map(|e| e.block),
            item: e.as_ref().map(|e| e.item),
            message: e.map_or_else(String::new, |e| e.message),
        }
    })?;
    match (m.tool_change.procedure, d.tool_change) {
        (ToolChangeProcedure::SplitFiles, _) => {}
        (ToolChangeProcedure::M6 | ToolChangeProcedure::M6ThenProbe, _) if !d.supports.m6 => {
            return Err(err(
                code::MACHINE,
                format!(
                    "the machine asks for M6 tool changes, which {} does not support",
                    d.id
                ),
            ));
        }
        (procedure, _) => {
            return Err(err(
                code::UNSUPPORTED,
                format!("tool change procedure {procedure:?} is not implemented yet"),
            ));
        }
    }
    if d.tool_change != ToolChange::SplitFiles {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "dialect {} tool change {:?} is not implemented yet",
                d.id, d.tool_change
            ),
        ));
    }

    let origin = m.wcs_hint.get(&input.wcs).copied();
    let chain = m
        .chain(origin)
        .map_err(|e| err(code::MACHINE, e.to_string()))?;
    let index = |n: &str| chain.index(n);
    let (ix, iy, iz) = match (index("X"), index("Y"), index("Z")) {
        (Some(x), Some(y), Some(z)) => (x, y, z),
        _ => {
            return Err(err(
                code::MACHINE,
                "the machine needs linear axes X, Y and Z",
            ));
        }
    };
    let mut joints = Joints(vec![0.0; chain.joints().len()]);
    let mut at = input.start;
    let (k, _, feed_dec) = Writer {
        d,
        lines: vec![],
        last: BTreeMap::new(),
        feed: None,
    }
    .scale();

    let mut files = Vec::new();
    let mut w: Option<(u32, Writer)> = None;
    let finish =
        |(tool, mut w): (u32, Writer), files: &mut Vec<PostedFile>| -> Result<(), PostError> {
            w.line("M5".to_owned())?;
            w.line("M9".to_owned())?;
            let z = w.axes(&[('Z', input.safe_z)], true)?;
            w.line(format!("G0{z}"))?;
            w.line("M30".to_owned())?;
            let mut text = w.lines.join("\n");
            text.push('\n');
            files.push(PostedFile { tool, text });
            Ok(())
        };

    for (b, block) in input.program.blocks.iter().enumerate() {
        for (i, item) in block.items.iter().enumerate() {
            let at_item = |e: PostError| PostError {
                op_id: Some(block.source.op_id.clone()),
                block: Some(b),
                item: Some(i),
                ..e
            };
            let result: Result<(), PostError> = (|| {
                if let Item::ToolChange { tool, number } = item {
                    if w.as_ref().is_some_and(|(t, _)| t == number) {
                        return Ok(());
                    }
                    if let Some(prev) = w.take() {
                        finish(prev, &mut files)?;
                    }
                    let mut nw = Writer {
                        d,
                        lines: vec![],
                        last: BTreeMap::new(),
                        feed: None,
                    };
                    let name = input
                        .tool_names
                        .get(number)
                        .cloned()
                        .unwrap_or_else(|| tool.clone());
                    nw.comment(&format!("PathCraft job: {}", input.job_name))?;
                    nw.comment(&format!("Tool T{number}: {name}"))?;
                    nw.comment("Load this tool, then set Z zero for it before running")?;
                    nw.preamble(input.wcs)?;
                    // The first move goes to the clearance surface along Z (architecture §5).
                    let z = nw.axes(&[('Z', at.p.z)], true)?;
                    nw.line(format!("G0{z}"))?;
                    w = Some((*number, nw));
                    return Ok(());
                }
                let Some((_, out)) = w.as_mut() else {
                    return Err(err(
                        code::INVALID_IR,
                        "an item before the first tool change",
                    ));
                };
                match item {
                    Item::ToolChange { .. } => Ok(()),
                    Item::Spindle { rpm, dir } => match dir {
                        SpindleDir::Off => out.line("M5".to_owned()),
                        SpindleDir::Cw | SpindleDir::Ccw => {
                            let want = if *dir == SpindleDir::Cw {
                                MachineSpindleDir::Cw
                            } else {
                                MachineSpindleDir::Ccw
                            };
                            if !m.spindle.directions.contains(&want) {
                                return Err(err(
                                    code::UNSUPPORTED,
                                    format!("the spindle does not turn {want:?}"),
                                ));
                            }
                            let s = fmt_fixed(*rpm, d.decimals.rpm)
                                .ok_or_else(|| err(code::INVALID_IR, "rpm is not finite"))?;
                            let r = rounded(*rpm, d.decimals.rpm).unwrap_or(f64::NAN);
                            if !(r >= m.spindle.min_rpm && r <= m.spindle.max_rpm) {
                                return Err(err(
                                    code::RPM_LIMIT,
                                    format!(
                                        "S{s} is outside the spindle range {} to {}",
                                        m.spindle.min_rpm, m.spindle.max_rpm
                                    ),
                                ));
                            }
                            out.line(format!(
                                "{} S{s}",
                                if *dir == SpindleDir::Cw { "M3" } else { "M4" }
                            ))
                        }
                    },
                    Item::Coolant { flood, mist } => {
                        if !flood && !mist {
                            return out.line("M9".to_owned());
                        }
                        // Never M7 and M8 on one line (gcode.md §1).
                        if *mist {
                            if !d.supports.m7 {
                                return Err(err(
                                    code::UNSUPPORTED,
                                    format!("{} has no mist coolant (M7)", d.id),
                                ));
                            }
                            out.line("M7".to_owned())?;
                        }
                        if *flood {
                            if !d.supports.m8 {
                                return Err(err(
                                    code::UNSUPPORTED,
                                    format!("{} has no flood coolant (M8)", d.id),
                                ));
                            }
                            out.line("M8".to_owned())?;
                        }
                        Ok(())
                    }
                    Item::Dwell { seconds } => {
                        let p = fmt_fixed(*seconds, d.decimals.seconds)
                            .ok_or_else(|| err(code::INVALID_IR, "dwell is not finite"))?;
                        out.line(format!("G4 P{p}"))
                    }
                    Item::Comment(text) => out.comment(text),
                    Item::Pause { .. } => Err(err(
                        code::UNSUPPORTED,
                        "program pauses (M0) are not implemented yet",
                    )),
                    Item::Cycle(_) => {
                        Err(err(code::UNSUPPORTED, "drill cycle expansion lands in M1"))
                    }
                    Item::Reorient { .. } => Err(err(
                        code::UNSUPPORTED_AXIS_MODE,
                        "reorientation needs rotary output (M6)",
                    )),
                    Item::Move(mv) => {
                        if !matches!(mv.shape, Shape::Line) {
                            return Err(err(code::UNSUPPORTED, "arc output lands in M1"));
                        }
                        let hints: Vec<(usize, f64)> = mv
                            .hint
                            .iter()
                            .map(|h| {
                                chain
                                    .index(&h.joint)
                                    .map(|j| (j, pathcraft_geom::m::deg_to_rad(h.deg)))
                            })
                            .collect::<Option<_>>()
                            .ok_or_else(|| {
                                err(
                                    code::UNSUPPORTED_AXIS_MODE,
                                    "a joint hint names an axis the machine does not have",
                                )
                            })?;
                        let next = pathcraft_kin::ik(&chain, mv.to, &joints, &hints).map_err(
                            |e| match e {
                                pathcraft_kin::KinError::OutOfRange { .. } => {
                                    err(code::ENVELOPE, e.to_string())
                                }
                                pathcraft_kin::KinError::NeedsRotaryMotion => {
                                    err(code::UNSUPPORTED_AXIS_MODE, e.to_string())
                                }
                                _ => err(code::INVALID_IR, e.to_string()),
                            },
                        )?;
                        let v = |i: usize| next.0.get(i).copied().unwrap_or(f64::NAN);
                        let words = out.axes(&[('X', v(ix)), ('Y', v(iy)), ('Z', v(iz))], false)?;
                        let line = match mv.kind {
                            MoveKind::Rapid => (!words.is_empty()).then(|| format!("G0{words}")),
                            MoveKind::Feed { f, .. } => {
                                let s = fmt_fixed(f * k, feed_dec)
                                    .ok_or_else(|| err(code::INVALID_IR, "feed is not finite"))?;
                                // The limit applies to the feed as written (D25); a pure descent is a plunge.
                                let written = rounded(f * k, feed_dec).unwrap_or(f64::NAN) / k;
                                let delta = mv.to.p - at.p;
                                let plunge = delta.x == 0.0 && delta.y == 0.0 && delta.z < 0.0;
                                let (limit, name) = if plunge {
                                    (m.feeds.max_plunge, "max_plunge")
                                } else {
                                    (m.feeds.max_cut, "max_cut")
                                };
                                if !(written.is_finite() && written <= limit * (1.0 + 1e-9)) {
                                    return Err(err(
                                        code::FEED_LIMIT,
                                        format!(
                                            "F{s} is above the machine's {name} {limit} mm/min"
                                        ),
                                    ));
                                }
                                if words.is_empty() {
                                    // Nothing is written, so neither is F: the next feed move
                                    // must still write it.
                                    None
                                } else {
                                    let fw = if out.feed.as_ref() != Some(&s) {
                                        format!(" F{s}")
                                    } else {
                                        String::new()
                                    };
                                    out.feed = Some(s);
                                    Some(format!("G1{words}{fw}"))
                                }
                            }
                        };
                        // A move that rounds to no change writes nothing; the tool does not move.
                        if let Some(l) = line {
                            out.line(l)?;
                        }
                        joints = next;
                        at = mv.to;
                        Ok(())
                    }
                }
            })();
            result.map_err(at_item)?;
        }
    }
    if let Some(last) = w.take() {
        finish(last, &mut files)?;
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
