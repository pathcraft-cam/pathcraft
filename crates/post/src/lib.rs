//! Dialect-driven post processors (architecture §6).
//!
//! One generic RS-274 writer, configured by a `Dialect` value. Positions go through the machine's
//! kinematic chain (`kin::ik`) to joint values before they become words. The writer always emits
//! the mandatory preamble, starts with a retract along Z, writes one motion word per line, and
//! ends with the postamble (spindle off, coolant off, `G0 Z<safe_z>` in the WCS, `M30`; D26). In
//! a cutting tool's file the postamble skips the `M5` when the spindle is off already and the
//! retract when Z is at `safe_z` already; a laser file always writes both.
//! Anything it cannot express is an error with the operation and IR index, never an omission.
//!
//! **Rapids (gcode.md §1).** A file knows nothing about where the machine stands in XY when it
//! starts: the operator loaded a tool and set Z zero. So after the retract along Z, the first
//! motion of every file is a `G0` with both X and Y at that height: the first move itself when
//! it is such a rapid, else a rapid to the XY the program believes the tool is at, written
//! before the move. No descent and no cut comes before it. Every `G0` is then checked as it is
//! written (`rapid_to`): one that would change XY and Z on one line, or change XY below the
//! clearance height, is an `invalid_ir` error and writes nothing. A setup under the keep-down
//! policy (`retract: minimum`, D121) may change XY below the clearance height (`PostInput::
//! keep_down`), one axis at a time; linking keeps those rapids clear, and the oracle judges
//! them. A laser file's rapids cross at the highest focus height on their way (D161), below the
//! clearance height and in X and Y at once: linking keeps the head clear under their dog-leg
//! boxes, and the oracle judges the head there (oracle.md §2b step 4).
//!
//! **Rotary setups (M6, architecture §12.1).** A setup held by rotary workholding needs a dialect
//! with a verified `rotary` entry (`unsupported` otherwise) and a machine whose only rotary joint
//! is that workholding's, on the part side. Joint values come from the setup's chain, with the
//! joint turning about the WCS origin (D63), so X, Y and Z are the operation frame's coordinates
//! and the clearance height `safe_z` is the clearance cylinder's tangent height along the tool
//! axis. Every file writes the joint's angle in a `G0` of its own right after its retract, before
//! any other motion (the joint may stand anywhere when a file starts, D66), and a `Reorient` is a
//! `G0` with the rotary word alone; both happen only with Z at or above the clearance height,
//! where the whole tool is outside the cylinder at every angle (D64). The word is the unwrapped
//! angle in degrees with `decimals.deg` places, and an angle off that grid is an error naming
//! the nearest ones: a rounded index would turn every cut after it. Outside a `Simultaneous`
//! block no other move turns the joint. Laser work in a rotary setup is `unsupported`.
//!
//! **Simultaneous blocks (M7.10, module `simultaneous`).** A program with one is judged on the
//! setup's chain first (`ir::validate_on_chain`). A move in such a block may turn the joint: it
//! is written in the fewest equal parts whose path, joints linear between the rounded words,
//! stays within the dialect's `linearize_tol` of the IR's, each with the unwrapped rotary word, rounded; an
//! arc about the joint's own axis is one line. Each written point is checked against the travel
//! and the rotary range. A rapid's parts are `G0`s that turn the joint only with Z at or above
//! the clearance height and move no Z while it turns. A feed move that turns the joint is
//! written in inverse time (`G93`, D67, module `inverse`) on a dialect whose `G93` is
//! enabled (none until M7.2 checks LinuxCNC's), and is `unsupported` on any other. No rotary word
//! goes on a G2/G3. A move that keeps an angle a turn left off the words' grid is checked for
//! that rounding; a later block of another mode at such an angle is `unsupported`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod arc;
pub mod dialects;
mod fmt;
mod inverse;
mod simultaneous;

pub use dialects::Dialect;
pub use fmt::fmt_fixed;
pub use fmt::rounded;

use dialects::Comments;
use dialects::LaserOutput;
use dialects::ToolChange;
use dialects::Units;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Item;
use pathcraft_ir::LaserMode;
use pathcraft_ir::Move;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Machine;
use pathcraft_job::MachineLaser;
use pathcraft_job::SpindleDir as MachineSpindleDir;
use pathcraft_job::ToolChangeProcedure;
use pathcraft_job::WcsRegister;
use pathcraft_job::Workholding;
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
    pub const POWER_LIMIT: &str = "power_limit";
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
    /// The setup's workholding: rotary workholding turns the setup's chain about the WCS origin
    /// (D63) and asks for rotary output.
    pub workholding: &'a Workholding,
    pub dialect: &'a Dialect,
    pub wcs: WcsRegister,
    /// For the header comment.
    pub job_name: &'a str,
    /// Tool names by T number, for the header comment.
    pub tool_names: &'a BTreeMap<u32, String>,
    /// Whether the setup's rapids are judged under the keep-down policy (it uses `retract:
    /// minimum`, M2h.16, D121): a `G0` may then move in XY below the clearance height, which
    /// linking keeps clear of the material and fixtures; it still never moves in XY and along
    /// Z on one line.
    pub keep_down: bool,
}

/// One output file: with split-file tool changes, one per tool change, in the order to run
/// them. A tool that comes back later in the program gets another file with its T number. Laser
/// work gets a file of its own per laser (the controller runs it in laser mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedFile {
    /// The T number of the file's cutting tool; 0 in a laser file.
    pub tool: u32,
    /// The laser id (of the job's `lasers`) of a laser file; `None` in a cutting tool's file.
    pub laser: Option<String>,
    pub text: String,
}

/// What an open file holds: a cutting tool by T number, or a laser by id.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Head {
    Tool(u32),
    Laser(String),
}

/// A laser file's beam state as written (the controller's modal state).
#[derive(Debug, Clone, Default)]
struct Beam {
    /// M4 is active (armed).
    armed: bool,
    /// The S word last written, as formatted.
    written: Option<String>,
    /// The S word the next feed line carries when it differs from `written`.
    pending: Option<String>,
}

/// The lines one IR item wrote: in file `file` (an index into the posted files), `count` lines
/// from the 1-based line `first`. Items that write nothing (a move that rounds to no change, a
/// tool change to the loaded tool) have no entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemLines {
    pub block: usize,
    pub item: usize,
    pub file: usize,
    pub first: usize,
    pub count: usize,
}

/// The posted files and, in program order, the lines each IR item wrote ([`post_mapped`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    pub files: Vec<PostedFile>,
    pub lines: Vec<ItemLines>,
}

struct Writer<'a> {
    d: &'a Dialect,
    lines: Vec<String>,
    /// The last value written per axis letter and for F, as formatted.
    last: BTreeMap<char, String>,
    feed: Option<String>,
    /// Whether the controller is in inverse-time feed (`G93`, module `inverse`): set by a run of
    /// feed moves that turn a rotary joint, cleared by the `G94` before the next other feed move.
    inverse: bool,
    /// Whether this file has started the spindle and not stopped it since.
    spindle_on: bool,
    /// The beam of a laser file; `None` in a cutting tool's file.
    beam: Option<Beam>,
}

impl Writer<'_> {
    fn new(d: &Dialect) -> Writer<'_> {
        Writer {
            d,
            lines: vec![],
            last: BTreeMap::new(),
            feed: None,
            inverse: false,
            spindle_on: false,
            beam: None,
        }
    }

    /// The S word of a laser file's feed line (its power), empty when the controller already
    /// has it or the file is a cutting tool's.
    fn s_word(&mut self) -> String {
        let Some(beam) = self.beam.as_mut() else {
            return String::new();
        };
        match &beam.pending {
            Some(s) if beam.written.as_ref() != Some(s) => {
                beam.written = Some(s.clone());
                format!(" S{s}")
            }
            _ => String::new(),
        }
    }

    /// Before a rapid in a laser file: `S0` unless the beam is disarmed or dark already. GRBL's
    /// laser mode darkens G0 by itself, but the program says it (oracle.md §2b).
    fn dark_before_rapid(&mut self) -> Result<(), PostError> {
        let lit = self
            .beam
            .as_ref()
            .is_some_and(|b| b.armed && b.written.as_deref() != Some("0"));
        if lit {
            self.line("S0".to_owned())?;
            if let Some(b) = self.beam.as_mut() {
                b.written = Some("0".to_owned());
            }
        }
        Ok(())
    }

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

    /// A comment line. Its text is sanitised for every dialect: only printable ASCII, no `(`,
    /// `)` or `;` (they would end or nest the comment), and none of `!`, `~` and `?`, GRBL's
    /// real-time characters, which it intercepts on receipt wherever they are in the stream
    /// (gcode.md §1): a `!` in a job name would hold the feed.
    fn comment(&mut self, text: &str) -> Result<(), PostError> {
        let room = self.d.max_line_len.saturating_sub(2);
        let clean: String = text
            .chars()
            .map(|c| {
                let keep = (c.is_ascii_graphic() || c == ' ')
                    && !matches!(c, '(' | ')' | ';' | '!' | '~' | '?');
                if keep { c } else { '_' }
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

    /// The position last written for an axis letter (mm), if one was written.
    fn written(&self, letter: char) -> Option<f64> {
        let (k, _, _) = self.scale();
        let v: f64 = self.last.get(&letter)?.parse().ok()?;
        Some(v / k)
    }

    /// The feed word for `s` (formatted), empty when the controller already has it.
    /// The F word of a feed line in units per minute (`G94`); in inverse time it writes the
    /// `G94` first, which forgets F, so the word is written again.
    fn feed_word(&mut self, s: String) -> Result<String, PostError> {
        if self.inverse {
            self.line("G94".to_owned())?;
            self.inverse = false;
            self.feed = None;
        }
        let fw = if self.feed.as_ref() != Some(&s) {
            format!(" F{s}")
        } else {
            String::new()
        };
        self.feed = Some(s);
        Ok(fw)
    }

    /// Whether this file has written X and Y: until then the machine's XY is unknown.
    fn knows_xy(&self) -> bool {
        self.last.contains_key(&'X') && self.last.contains_key(&'Y')
    }

    /// Whether `v` (mm) formats as the word last written for `letter`.
    fn same_as_written(&self, letter: char, v: f64) -> Result<bool, PostError> {
        let (k, dec, _) = self.scale();
        let s = fmt_fixed(v * k, dec)
            .ok_or_else(|| err(code::INVALID_IR, format!("{letter} is not finite")))?;
        Ok(self.last.get(&letter) == Some(&s))
    }

    /// Whether `v` (mm) would be written below the word last written for `letter`.
    fn below_written(&self, letter: char, v: f64) -> bool {
        let (k, dec, _) = self.scale();
        let old: Option<f64> = self.last.get(&letter).and_then(|s| s.parse().ok());
        matches!((rounded(v * k, dec), old), (Some(new), Some(old)) if new < old)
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
        if self.d.supports.g94 {
            modes.push_str(" G94");
        }
        self.line(modes)?;
        // The cancel words the dialect writes (D102: none on stock Smoothieware, which documents
        // neither cutter compensation nor canned cycles).
        let cancel: Vec<&str> = [
            (self.d.supports.g40, "G40"),
            (self.d.supports.g80, "G80"),
            (self.d.supports.g49, "G49"),
        ]
        .into_iter()
        .filter_map(|(on, w)| on.then_some(w))
        .collect();
        if !cancel.is_empty() {
            self.line(cancel.join(" "))?;
        }
        // Exact path where the controller documents it (D29, gcode.md §1).
        if self.d.supports.g61 {
            self.line("G61".to_owned())?;
        }
        self.line(format!("{wcs:?}"))
    }
}

/// The error of laser work in a program for a dialect without a laser mode: a beam's power is
/// never dropped to post its moves as a spindle's (AGENTS.md rule 2).
fn no_laser(d: &Dialect) -> PostError {
    err(
        code::UNSUPPORTED,
        format!(
            "dialect {} has no laser output: the program arms a laser or gives a move a beam \
             power, which only a dialect with a laser mode can write",
            d.id
        ),
    )
}

/// Refuses a program with laser work (an `Item::Laser`, a `MoveKind::Beam`) for a dialect
/// without a laser mode, at its first such item, before anything is written.
fn refuse_laser(program: &Program, d: &Dialect) -> Result<(), PostError> {
    if d.laser.is_some() {
        return Ok(());
    }
    for (b, block) in program.blocks.iter().enumerate() {
        for (i, item) in block.items.iter().enumerate() {
            let laser = match item {
                Item::Laser { .. } => true,
                Item::Move(mv) => match mv.kind {
                    MoveKind::Beam { .. } => true,
                    MoveKind::Rapid | MoveKind::Feed { .. } => false,
                },
                Item::ToolChange { .. }
                | Item::Spindle { .. }
                | Item::Coolant { .. }
                | Item::Dwell { .. }
                | Item::Reorient { .. }
                | Item::Cycle(_)
                | Item::Pause { .. }
                | Item::Comment(_) => false,
            };
            if laser {
                return Err(PostError {
                    op_id: Some(block.source.op_id.clone()),
                    block: Some(b),
                    item: Some(i),
                    ..no_laser(d)
                });
            }
        }
    }
    Ok(())
}

/// A laser file up to its first motion: the header naming the laser and the controller
/// settings it needs, the preamble, and the move to the clearance surface along Z.
fn laser_file<'a>(
    input: &PostInput<'a>,
    lo: &LaserOutput,
    ml: &MachineLaser,
    tool: &str,
    z: f64,
) -> Result<Writer<'a>, PostError> {
    let d = input.dialect;
    let full = fmt_fixed(ml.s_full, lo.s_decimals)
        .filter(|_| ml.s_full > 0.0 && rounded(ml.s_full, lo.s_decimals) == Some(ml.s_full))
        .ok_or_else(|| {
            err(
                code::MACHINE,
                format!(
                    "the machine's laser.s_full {} is not an S value {} can write (a number \
                     above 0 with at most {} decimals)",
                    ml.s_full, d.id, lo.s_decimals
                ),
            )
        })?;
    let mut nw = Writer::new(d);
    nw.comment(&format!("PathCraft job: {}", input.job_name))?;
    nw.comment(&format!("Laser: {tool}"))?;
    nw.comment(&format!(
        "Laser mode: set {} and {}={full} before running",
        lo.mode_setting, lo.full_power_setting
    ))?;
    nw.comment("Fit the laser, then set Z zero at its focus before running")?;
    if let Some(why) = d.not_accepted {
        nw.comment(why)?;
    }
    if let Some(note) = d.config_note {
        nw.comment(note)?;
    }
    if let Some(note) = arc_segments_note(d, input.machine)? {
        nw.comment(&note)?;
    }
    nw.preamble(input.wcs)?;
    let zw = nw.axes(&[('Z', z)], true)?;
    nw.line(format!("G0{zw}"))?;
    nw.beam = Some(Beam::default());
    Ok(nw)
}

/// Arms (M4 with the beam dark) or disarms (M5) the laser of a laser file. Constant power (M3)
/// is refused: it keeps burning while the machine stands still (oracle.md §2b).
fn arm(out: &mut Writer<'_>, mode: LaserMode) -> Result<(), PostError> {
    let id = out.d.id;
    let Some(beam) = out.beam.as_mut() else {
        return Err(err(
            code::INVALID_IR,
            "a laser item in a cutting tool's file",
        ));
    };
    let m4 = out.d.supports.m4;
    match mode {
        // A laser mode arms with M4; a dialect without M4 cannot run one.
        LaserMode::Dynamic if !m4 => Err(err(
            code::UNSUPPORTED,
            format!("{id} has no M4 to arm a laser with dynamic power"),
        )),
        LaserMode::Dynamic => {
            beam.armed = true;
            beam.written = Some("0".to_owned());
            beam.pending = None;
            out.line("M4 S0".to_owned())
        }
        LaserMode::Off => {
            beam.armed = false;
            out.line("M5".to_owned())
        }
        LaserMode::Constant => Err(err(
            code::UNSUPPORTED,
            format!(
                "{id} writes dynamic laser power (M4) only: constant power (M3) keeps the beam \
                 burning while the machine stands still or slows down"
            ),
        )),
    }
}

/// The S word of a beam power (a fraction of full power): `power × s_full` on the dialect's S
/// grid. 0 is `0`. A burning power has to lie in the machine's range, and its written value too:
/// where rounding to the nearest S would leave the range, the S on the grid next to it inside
/// the range is written (less than one grid step from the exact value); a burning power whose
/// nearest S is S0, or that has no S inside the range, is an error.
fn laser_s(lo: &LaserOutput, ml: &MachineLaser, power: f64) -> Result<String, PostError> {
    if power == 0.0 {
        return Ok("0".to_owned());
    }
    if !(ml.s_full.is_finite() && ml.s_full > 0.0) {
        return Err(err(
            code::MACHINE,
            format!("the machine's laser.s_full {} is not above 0", ml.s_full),
        ));
    }
    if !ml.allows(power) {
        return Err(err(
            code::POWER_LIMIT,
            format!(
                "beam power {power} is outside the machine's laser range {} to {}",
                ml.power_min, ml.power_max
            ),
        ));
    }
    let dec = lo.s_decimals;
    let exact = power * ml.s_full;
    let mut scale = 1.0;
    for _ in 0..dec {
        scale *= 10.0;
    }
    let fits = |v: f64| -> Option<String> {
        let r = rounded(v, dec)?;
        (r > 0.0 && ml.allows(r / ml.s_full)).then(|| fmt_fixed(r, dec))?
    };
    let nearest = rounded(exact, dec).unwrap_or(f64::NAN);
    let down = (exact * scale).floor() / scale;
    let up = (exact * scale).ceil() / scale;
    let other = if nearest <= exact { up } else { down };
    if nearest > 0.0
        && let Some(s) = fits(nearest).or_else(|| fits(other))
    {
        return Ok(s);
    }
    let s = fmt_fixed(exact, dec).unwrap_or_default();
    Err(err(
        if nearest == 0.0 {
            code::UNSUPPORTED
        } else {
            code::POWER_LIMIT
        },
        format!(
            "beam power {power} would be written as S{s} (S{} is full power), which {}",
            fmt_fixed(ml.s_full, dec).unwrap_or_default(),
            if nearest == 0.0 {
                "does not burn; raise the power".to_owned()
            } else {
                format!(
                    "leaves the machine's laser range {} to {}",
                    ml.power_min, ml.power_max
                )
            }
        ),
    ))
}

/// The header comment of a dialect whose controller cuts arcs within a configured tolerance
/// (`Dialect::arc_segments`, D94): the value the machine definition states, which the program
/// relies on. `None` for a dialect without such a setting. A machine that does not state the
/// value, or states one the controller cannot hold, is an error: nothing is posted for a
/// controller whose arcs may lie anywhere.
fn arc_segments_note(d: &Dialect, m: &Machine) -> Result<Option<String>, PostError> {
    let Some(a) = d.arc_segments else {
        return Ok(None);
    };
    let Some(t) = m.controller.arc_tolerance_mm else {
        return Err(err(
            code::MACHINE,
            format!(
                "the machine definition does not state `controller.arc_tolerance_mm`, which a \
                 {} machine needs: the value of `{}` in the controller's configuration ({} to \
                 {} mm; {} unless the configuration sets it)",
                d.id, a.setting, a.min_mm, a.max_mm, a.default_mm
            ),
        ));
    };
    if !(t >= a.min_mm && t <= a.max_mm) {
        return Err(err(
            code::MACHINE,
            format!(
                "the machine's `controller.arc_tolerance_mm` {t} is not a value {} holds for \
                 `{}` ({} to {} mm)",
                d.id, a.setting, a.min_mm, a.max_mm
            ),
        ));
    }
    Ok(Some(format!(
        "Controller config: {} {t} or smaller",
        a.setting
    )))
}

/// The first of the IR checks' errors, as the post reports it.
fn ir_error(errs: Vec<pathcraft_ir::IrError>) -> PostError {
    let e = errs.into_iter().next();
    PostError {
        code: e.as_ref().map_or(code::INVALID_IR, |e| e.code),
        op_id: e.as_ref().map(|e| e.op_id.clone()),
        block: e.as_ref().map(|e| e.block),
        item: e.as_ref().map(|e| e.item),
        message: e.map_or_else(String::new, |e| e.message),
    }
}

/// Posts `input.program`. Returns one file per tool change for split-file tool changes.
pub fn post(input: &PostInput<'_>) -> Result<Vec<PostedFile>, PostError> {
    post_mapped(input).map(|p| p.files)
}

/// [`post`], with the lines each IR item wrote (for the 3D view: a picked toolpath segment shows
/// its G-code line). The files are the bytes `post` returns.
pub fn post_mapped(input: &PostInput<'_>) -> Result<Posted, PostError> {
    let d = input.dialect;
    let m = input.machine;
    let rotary: Vec<&str> = m
        .axes
        .iter()
        .filter_map(|a| match a {
            pathcraft_job::Axis::Rotary { name, .. } => Some(name.as_str()),
            pathcraft_job::Axis::Linear { .. } => None,
        })
        .collect();
    pathcraft_ir::validate_with_joints(input.program, input.start, &rotary).map_err(ir_error)?;
    refuse_laser(input.program, d)?;
    let arc_note = arc_segments_note(d, m)?;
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
        .setup_chain(input.workholding, origin)
        .map_err(|e| err(code::MACHINE, e.to_string()))?;
    // A Simultaneous block is judged in full only on the machine's chain (architecture §4,
    // invariant 2): every pose reachable, the joint turning the way each move turns the tool.
    if input
        .program
        .blocks
        .iter()
        .any(|b| b.axis_mode == AxisMode::Simultaneous)
    {
        pathcraft_ir::validate_on_chain(input.program, input.start, &chain).map_err(ir_error)?;
    }
    let rotary = rotary_setup(input, &chain)?;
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
    let (k, dec, feed_dec) = Writer::new(d).scale();
    let mc = MoveCtx {
        d,
        m,
        chain: &chain,
        ix,
        iy,
        iz,
        k,
        dec,
        feed_dec,
        safe_z: input.safe_z,
        keep_down: input.keep_down,
        rotary,
    };
    // A rotary setup measures heights in joint values: they start at the start pose's.
    if mc.rotary.is_some() {
        joints = mc.ik(input.start, &joints, &[])?;
    }

    let mut files = Vec::new();
    let mut map = Vec::new();
    let mut w: Option<(Head, Writer)> = None;
    let finish =
        |(head, mut w): (Head, Writer), files: &mut Vec<PostedFile>| -> Result<(), PostError> {
            // A file never ends in inverse time: the controller's next program, or the
            // operator's next command, reads F per minute.
            if w.inverse {
                w.line("G94".to_owned())?;
                w.inverse = false;
            }
            if matches!(head, Head::Tool(_)) {
                // Each once: the program's own spindle stop and its last retract to the
                // clearance height already count.
                if w.spindle_on {
                    w.line("M5".to_owned())?;
                    w.spindle_on = false;
                }
                w.line("M9".to_owned())?;
                let z = w.axes(&[('Z', input.safe_z)], false)?;
                if !z.is_empty() {
                    w.line(format!("G0{z}"))?;
                }
            } else {
                // A laser file always turns the beam off (M5) and retracts; it has no coolant
                // words.
                w.line("M5".to_owned())?;
                let z = w.axes(&[('Z', input.safe_z)], true)?;
                w.line(format!("G0{z}"))?;
            }
            // The program end word where the controller documents one; a stock Smoothieware
            // file ends after its postamble (D101).
            if d.supports.m30 {
                w.line("M30".to_owned())?;
            }
            let mut text = w.lines.join("\n");
            text.push('\n');
            let (tool, laser) = match head {
                Head::Tool(t) => (t, None),
                Head::Laser(id) => (0, Some(id)),
            };
            files.push(PostedFile { tool, laser, text });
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
            // Where this item's lines start: the open file and its length so far. A new file
            // (a tool change) starts at its first line.
            let before = w.as_ref().map(|(_, out)| (files.len(), out.lines.len()));
            let result: Result<(), PostError> = (|| {
                if let Item::Laser { tool, mode } = item {
                    if mc.rotary.is_some() {
                        return Err(err(
                            code::UNSUPPORTED,
                            "laser work in a rotary setup is not implemented",
                        ));
                    }
                    let (Some(lo), Some(ml)) = (d.laser.as_ref(), m.laser.as_ref()) else {
                        return Err(match d.laser {
                            None => no_laser(d),
                            Some(_) => err(
                                code::MACHINE,
                                "the program arms a laser, and the machine has none (its \
                                 definition has no `laser`)",
                            ),
                        });
                    };
                    let head = Head::Laser(tool.clone());
                    if w.as_ref().is_none_or(|(h, _)| *h != head) {
                        if let Some(prev) = w.take() {
                            finish(prev, &mut files)?;
                        }
                        let nw = laser_file(input, lo, ml, tool, at.p.z)?;
                        w = Some((head, nw));
                    }
                    let Some((_, out)) = w.as_mut() else {
                        return Err(err(code::INVALID_IR, "no file for the laser"));
                    };
                    return arm(out, *mode);
                }
                if let Item::ToolChange { tool, number } = item {
                    if w.as_ref().is_some_and(|(h, _)| *h == Head::Tool(*number)) {
                        return Ok(());
                    }
                    if let Some(prev) = w.take() {
                        finish(prev, &mut files)?;
                    }
                    let mut nw = Writer::new(d);
                    let name = input
                        .tool_names
                        .get(number)
                        .cloned()
                        .unwrap_or_else(|| tool.clone());
                    nw.comment(&format!("PathCraft job: {}", input.job_name))?;
                    nw.comment(&format!("Tool T{number}: {name}"))?;
                    nw.comment("Load this tool, then set Z zero for it before running")?;
                    if let Some(why) = d.not_accepted {
                        nw.comment(why)?;
                    }
                    if let Some(note) = d.config_note {
                        nw.comment(note)?;
                    }
                    if let Some(note) = &arc_note {
                        nw.comment(note)?;
                    }
                    if let Some(r) = &mc.rotary {
                        for note in &r.notes {
                            nw.comment(note)?;
                        }
                    }
                    nw.preamble(input.wcs)?;
                    // The first move goes to the clearance surface along Z (architecture §5).
                    // X and Y stay unknown: the file's first motion writes both (`write_move`).
                    let z = nw.axes(&[('Z', mc.height(at, &joints)?)], true)?;
                    nw.line(format!("G0{z}"))?;
                    // A rotary joint may stand anywhere when the file starts: its angle comes
                    // next, on the clearance surface, before any other motion (D66).
                    if mc.rotary.is_some() {
                        rotate_to(&mc, &mut nw, &joints, true, &|| Ok(()))?;
                    }
                    w = Some((Head::Tool(*number), nw));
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
                        SpindleDir::Off => {
                            out.spindle_on = false;
                            out.line("M5".to_owned())
                        }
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
                            if *dir != SpindleDir::Cw && !d.supports.m4 {
                                return Err(err(
                                    code::UNSUPPORTED,
                                    format!("{} has no counter-clockwise spindle start (M4)", d.id),
                                ));
                            }
                            out.spindle_on = true;
                            out.line(format!(
                                "{} S{s}",
                                if *dir == SpindleDir::Cw { "M3" } else { "M4" }
                            ))
                        }
                    },
                    Item::Coolant { .. } if out.beam.is_some() => Err(err(
                        code::UNSUPPORTED,
                        format!(
                            "{} writes no coolant words in a laser file (air assist is not \
                             modelled)",
                            d.id
                        ),
                    )),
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
                    Item::Reorient { axis, hint, to } => {
                        if mc.rotary.is_none() {
                            return Err(err(
                                code::UNSUPPORTED_AXIS_MODE,
                                "a reorientation needs a setup held by rotary workholding",
                            ));
                        }
                        write_reorient(&mc, out, &mut joints, &mut at, *axis, hint, *to)
                    }
                    Item::Laser { .. } => Ok(()),
                    Item::Move(mv) => {
                        if let MoveKind::Beam { power, .. } = mv.kind {
                            let (Some(lo), Some(ml), Some(beam)) =
                                (d.laser.as_ref(), m.laser.as_ref(), out.beam.as_mut())
                            else {
                                return Err(no_laser(d));
                            };
                            beam.pending = Some(laser_s(lo, ml, power)?);
                        }
                        write_move(&mc, out, &mut joints, &mut at, mv, block.axis_mode)
                    }
                }
            })();
            result.map_err(at_item)?;
            if let Some((_, out)) = w.as_ref() {
                let start = match before {
                    Some((file, n)) if file == files.len() => n,
                    _ => 0,
                };
                let count = out.lines.len().saturating_sub(start);
                if count > 0 {
                    map.push(ItemLines {
                        block: b,
                        item: i,
                        file: files.len(),
                        first: start + 1,
                        count,
                    });
                }
            }
        }
    }
    if let Some(last) = w.take() {
        finish(last, &mut files)?;
    }
    Ok(Posted { files, lines: map })
}

/// What writing a move needs besides the writer and the position.
struct MoveCtx<'a> {
    d: &'a Dialect,
    m: &'a Machine,
    chain: &'a pathcraft_kin::Chain,
    ix: usize,
    iy: usize,
    iz: usize,
    /// Output units per mm, and the decimals of lengths and feeds.
    k: f64,
    dec: usize,
    feed_dec: usize,
    /// The clearance height (mm; along the tool axis in the operation frame of a rotary setup):
    /// no rapid changes XY below it, unless `keep_down`.
    safe_z: f64,
    /// The keep-down policy: XY rapids below `safe_z` are linking's to keep clear.
    keep_down: bool,
    /// The rotary joint of a rotary setup.
    rotary: Option<RotarySetup>,
}

/// What a rotary setup writes for its joint.
struct RotarySetup {
    /// The joint's index in the chain and its word.
    index: usize,
    letter: char,
    /// The header lines: where the WCS origin is (D63), and the controller setting the output
    /// relies on.
    notes: [String; 2],
}

/// A kinematics error as the post reports it.
fn kin_error(e: pathcraft_kin::KinError) -> PostError {
    match e {
        pathcraft_kin::KinError::OutOfRange { .. } => err(code::ENVELOPE, e.to_string()),
        pathcraft_kin::KinError::NeedsRotaryMotion
        | pathcraft_kin::KinError::Unreachable
        | pathcraft_kin::KinError::BadHint { .. } => {
            err(code::UNSUPPORTED_AXIS_MODE, e.to_string())
        }
        _ => err(code::INVALID_IR, e.to_string()),
    }
}

/// The rotary joint of a rotary setup, after checking that the dialect and the machine can
/// write it; `None` for a table setup.
fn rotary_setup(
    input: &PostInput<'_>,
    chain: &pathcraft_kin::Chain,
) -> Result<Option<RotarySetup>, PostError> {
    let Workholding::Rotary { joint, .. } = input.workholding else {
        return Ok(None);
    };
    let d = input.dialect;
    let Some(out) = d.rotary.as_ref() else {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "dialect {} has no verified rotary output: a setup held by rotary workholding \
                 needs rotary words",
                d.id
            ),
        ));
    };
    if out.wrap != dialects::Wrap::Continuous {
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "dialect {} moves its rotary axes the {:?} way; the posts write for continuous \
                 axes only (D66)",
                d.id, out.wrap
            ),
        ));
    }
    let index = match (chain.single_part_rotary(), chain.index(joint)) {
        (Some(r), Some(j)) if r == j => r,
        _ => {
            return Err(err(
                code::UNSUPPORTED_AXIS_MODE,
                format!(
                    "rotary output needs a machine whose only rotary axis is {joint}, on the part \
                     side"
                ),
            ));
        }
    };
    // D64's argument needs the joint across the tool axis: a tool at the tangent height clears
    // the cylinder at every angle only then. A joint along the tool axis (a rotary table) and an
    // oblique one are not written; nor is a letter RS274 gives another axis (A about X, B about
    // Y, C about Z; gcode.md §2 item 15).
    let dir = chain
        .joints()
        .get(index)
        .map(|j| j.dir.get())
        .unwrap_or(Vec3::ZERO);
    let tool_axis = Vec3::new(0.0, 0.0, 1.0);
    if dir.dot(tool_axis).abs() > 1e-9 {
        return Err(err(
            code::UNSUPPORTED_AXIS_MODE,
            format!(
                "rotary axis {joint} is not across the tool axis: indexed output needs a joint \
                 perpendicular to it (an A or B axis), which the clearance cylinder relies on"
            ),
        ));
    }
    let parallel_to = match joint.as_str() {
        "A" => Some(Vec3::new(1.0, 0.0, 0.0)),
        "B" => Some(Vec3::new(0.0, 1.0, 0.0)),
        "C" => Some(tool_axis),
        _ => None,
    };
    if let Some(p) = parallel_to
        && (dir.dot(p).abs() - 1.0).abs() > 1e-9
    {
        return Err(err(
            code::UNSUPPORTED_AXIS_MODE,
            format!(
                "rotary axis {joint} turns about ({}, {}, {}), not the machine axis RS274 gives \
                 the letter {joint}",
                dir.x, dir.y, dir.z
            ),
        ));
    }
    let mut letters = joint.chars();
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return Err(err(
            code::UNSUPPORTED,
            format!("rotary axis {joint} is not a single letter"),
        ));
    };
    if !out.letters.contains(&joint.as_str()) {
        return Err(err(
            code::UNSUPPORTED,
            format!("dialect {} has no rotary word {joint}", d.id),
        ));
    }
    // The linear axes across the joint: the operator zeroes them on its centreline (D63).
    let dir = chain
        .joints()
        .get(index)
        .map(|j| j.dir.get())
        .unwrap_or(Vec3::ZERO);
    let across: Vec<&str> = chain
        .joints()
        .iter()
        .filter(|j| !j.is_rotary() && j.dir.get().dot(dir).abs() <= 1e-9)
        .map(|j| j.name.as_str())
        .collect();
    Ok(Some(RotarySetup {
        index,
        letter,
        notes: [
            format!(
                "Origin on the {joint} axis: zero {} on its centreline",
                across.join(" and ")
            ),
            format!(
                "Controller config: {}",
                out.config_note.replace("{axis}", joint)
            ),
        ],
    }))
}

impl MoveCtx<'_> {
    /// The height of a pose for the clearance rules and the retracts: its Z in the workpiece
    /// frame for a table setup, the joint Z (along the tool axis in the operation frame) for a
    /// rotary one.
    fn height(&self, at: Pose, joints: &Joints) -> Result<f64, PostError> {
        if self.rotary.is_none() {
            return Ok(at.p.z);
        }
        Ok(self.xyz(&self.ik(at, joints, &[])?)[2])
    }

    /// Joint values for a pose (inverse kinematics; the envelope is checked) that keep the
    /// rotary joints' angles: outside a `Simultaneous` block only a reorientation turns one
    /// (`write_reorient`).
    fn ik(&self, to: Pose, prev: &Joints, hints: &[(usize, f64)]) -> Result<Joints, PostError> {
        let next = self.solve(to, prev, hints)?;
        let turns = self
            .chain
            .joints()
            .iter()
            .enumerate()
            .any(|(i, j)| j.is_rotary() && next.0.get(i).copied() != prev.0.get(i).copied());
        if turns {
            return Err(err(
                code::UNSUPPORTED_AXIS_MODE,
                "the move turns a rotary joint; outside a Simultaneous block only a \
                 reorientation turns one (architecture §12.1)",
            ));
        }
        Ok(next)
    }

    /// Joint values for a pose (inverse kinematics; the envelope is checked), the rotary joints
    /// keeping their angles unless the pose or a hint needs another.
    fn solve(&self, to: Pose, prev: &Joints, hints: &[(usize, f64)]) -> Result<Joints, PostError> {
        // The rotary joints keep their angles, given to `ik` as hints: a pose at the current
        // angle gets that angle exactly, where an angle solved again from the pose's axis can
        // differ from it in the last bits (30° is not exact in radians) and would read as a turn.
        let mut keep = hints.to_vec();
        for (i, j) in self.chain.joints().iter().enumerate() {
            if j.is_rotary()
                && !keep.iter().any(|h| h.0 == i)
                && let Some(&angle) = prev.0.get(i)
            {
                keep.push((i, angle));
            }
        }
        let next = match pathcraft_kin::ik(self.chain, to, prev, &keep) {
            Ok(next) => next,
            // The pose needs another angle than the current one: solved freely, the check
            // below names the turn.
            Err(pathcraft_kin::KinError::BadHint { .. }) => self.ik_turning(to, prev, hints)?,
            Err(e) => return Err(kin_error(e)),
        };
        Ok(next)
    }

    /// The rotary joint's angle in `j` (radians), on a rotary setup.
    fn angle(&self, j: &Joints) -> Option<f64> {
        self.rotary.as_ref().and_then(|r| j.0.get(r.index).copied())
    }

    /// Joint values for a pose, rotary joints free to turn.
    fn ik_turning(
        &self,
        to: Pose,
        prev: &Joints,
        hints: &[(usize, f64)],
    ) -> Result<Joints, PostError> {
        pathcraft_kin::ik(self.chain, to, prev, hints).map_err(kin_error)
    }

    /// X, Y and Z of joint values.
    fn xyz(&self, j: &Joints) -> [f64; 3] {
        let v = |i: usize| j.0.get(i).copied().unwrap_or(f64::NAN);
        [v(self.ix), v(self.iy), v(self.iz)]
    }

    /// The feed as written, checked against the machine limit (D25): `max_plunge` for a pure
    /// descent, `max_cut` otherwise. A feed that is written as `F0` is an error: the IR's feed
    /// is above 0, and a controller given F0 stops with an error or does not move.
    fn feed(&self, f: f64, plunge: bool) -> Result<String, PostError> {
        let s = fmt_fixed(f * self.k, self.feed_dec)
            .ok_or_else(|| err(code::INVALID_IR, "feed is not finite"))?;
        let written = rounded(f * self.k, self.feed_dec).unwrap_or(f64::NAN) / self.k;
        if written.is_finite() && written <= 0.0 {
            return Err(err(
                code::UNSUPPORTED,
                format!(
                    "a feed of {f} mm/min would be written as F{s}, which moves nothing; raise \
                     the operation's feed"
                ),
            ));
        }
        let (limit, name) = if plunge {
            (self.m.feeds.max_plunge, "max_plunge")
        } else {
            (self.m.feeds.max_cut, "max_cut")
        };
        if !(written.is_finite() && written <= limit * (1.0 + 1e-9)) {
            return Err(err(
                code::FEED_LIMIT,
                format!("F{s} is above the machine's {name} {limit} mm/min"),
            ));
        }
        Ok(s)
    }

    /// A joint X, Y or Z value (mm) inside the machine's travel (when the WCS origin is known).
    fn check_travel(&self, index: usize, value: f64) -> Result<(), PostError> {
        if let Some(j) = self.chain.joints().get(index)
            && let pathcraft_kin::JointKind::Linear {
                limits: Some((min, max)),
            } = j.kind
            && !(value >= min - 1e-9 && value <= max + 1e-9)
        {
            return Err(err(
                code::ENVELOPE,
                format!(
                    "joint {} would move to {value}, outside {min} to {max}",
                    j.name
                ),
            ));
        }
        Ok(())
    }

    /// The workpiece displacement per unit of joint X, Y and Z at `j`, when it is a rotation or
    /// reflection (unit, perpendicular): then circles stay circles in joint space.
    fn frame(&self, j: &Joints) -> Option<[Vec3; 3]> {
        let base = pathcraft_kin::fk(self.chain, j).ok()?.p;
        let mut d = [Vec3::ZERO; 3];
        for (slot, i) in d.iter_mut().zip([self.ix, self.iy, self.iz]) {
            let mut v = j.clone();
            *v.0.get_mut(i)? += 1.0;
            *slot = pathcraft_kin::fk(self.chain, &v).ok()?.p - base;
        }
        for (a, da) in d.iter().enumerate() {
            for (b, db) in d.iter().enumerate() {
                let want = if a == b { 1.0 } else { 0.0 };
                if (da.dot(*db) - want).abs() > 1e-9 {
                    return None;
                }
            }
        }
        Some(d)
    }
}

/// Writes one IR move (architecture §4, §6). In a `Simultaneous` block of a rotary setup a move
/// may turn the rotary joint (`write_turning`); a move that keeps the angle a turn left off the
/// rotary words' grid is checked for that angle's rounding (`simultaneous::check_kept_angle`).
/// Any other block keeps the joint, at an angle on the grid.
fn write_move(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    joints: &mut Joints,
    at: &mut Pose,
    mv: &Move,
    mode: AxisMode,
) -> Result<(), PostError> {
    let hints = joint_hints(c, &mv.hint)?;
    let simultaneous = mode == AxisMode::Simultaneous && c.rotary.is_some();
    let next = if simultaneous {
        c.solve(mv.to, joints, &hints)?
    } else {
        c.ik(mv.to, joints, &hints)?
    };
    let turns = simultaneous && c.angle(&next) != c.angle(joints);
    if !turns
        && let Some(angle) = c.angle(joints)
        && !simultaneous::on_grid(c, angle)
    {
        if !simultaneous {
            return Err(err(
                code::UNSUPPORTED,
                format!(
                    "a {mode:?} block at the angle {}° a Simultaneous block left, which is not \
                     a multiple of the controller's resolution; a reorientation sets an exact \
                     angle",
                    angle * 180.0 / pathcraft_geom::m::PI
                ),
            ));
        }
        simultaneous::check_kept_angle(c, *at, mv)?;
    }
    let rapid_line = mv.kind == MoveKind::Rapid && matches!(mv.shape, Shape::Line);
    if !out.knows_xy() {
        // The first motion of a file: where the machine stands in XY is unknown, so both words
        // are written at the height the file retracted to, before anything descends or cuts.
        // The move itself does that when it is a rapid at that height that keeps the rotary
        // joint; any other move gets a rapid to the XY the program believes the tool is at
        // first.
        let own = rapid_line && !turns && out.same_as_written('Z', c.xyz(&next)[2])?;
        if !own {
            let here = c.ik(*at, joints, &[])?;
            rapid_to(c, out, c.xyz(&here), c.height(*at, joints)?, true, None)?;
        }
    }
    if turns {
        write_turning(c, out, joints, *at, &next, mv)?;
        *joints = next;
        *at = mv.to;
        return Ok(());
    }
    match mv.shape {
        Shape::Line => match mv.kind {
            MoveKind::Rapid => {
                let force = !out.knows_xy();
                let low = if c.rotary.is_some() {
                    c.xyz(joints)[2].min(c.xyz(&next)[2])
                } else {
                    at.p.z.min(mv.to.p.z)
                };
                rapid_to(c, out, c.xyz(&next), low, force, None)?;
            }
            MoveKind::Feed { f, .. } | MoveKind::Beam { f, .. } => {
                feed_to(c, out, f, c.xyz(&next))?
            }
        },
        Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let f = match mv.kind {
                MoveKind::Feed { f, .. } | MoveKind::Beam { f, .. } => f,
                MoveKind::Rapid => {
                    return Err(err(
                        code::UNSUPPORTED,
                        "a rapid move cannot be an arc (G0 moves on straight lines)",
                    ));
                }
            };
            let arc = WpArc {
                from: at.p,
                to: mv.to.p,
                center,
                normal,
                ccw,
                turns,
            };
            arc_to(c, out, joints, *at, &next, &arc, f)?;
        }
    }
    *joints = next;
    *at = mv.to;
    Ok(())
}

/// A move of a `Simultaneous` block that turns the rotary joint (architecture §12.1): the
/// joint values of its parts (`simultaneous::parts`), each a line with the unwrapped rotary
/// word. A rapid's lines are `G0`s that turn the joint only on the clearance surface; a feed
/// move's are `G1`s in inverse time (`G93`, D67, `inverse::feed_parts`). Never a G2/G3: a
/// rotary word goes on a straight line only (§7).
fn write_turning(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    joints: &Joints,
    at: Pose,
    next: &Joints,
    mv: &Move,
) -> Result<(), PostError> {
    let Some(r) = &c.rotary else {
        return Err(err(code::INVALID_IR, "a turning move in a table setup"));
    };
    let parts = simultaneous::parts(c, joints, at, next, mv)?;
    match mv.kind {
        MoveKind::Rapid => {
            let mut prev = joints.clone();
            for q in &parts {
                let angle = c
                    .angle(q)
                    .ok_or_else(|| err(code::INVALID_IR, "no value for the rotary joint"))?;
                let word = simultaneous::angle_word(c, r.index, angle)?;
                let low = c.xyz(&prev)[2].min(c.xyz(q)[2]);
                rapid_to(c, out, c.xyz(q), low, false, Some((r.letter, word)))?;
                prev = q.clone();
            }
            Ok(())
        }
        MoveKind::Feed { f, .. } => inverse::feed_parts(c, out, joints, &parts, f),
        MoveKind::Beam { .. } => Err(err(
            code::UNSUPPORTED,
            "a laser's move that turns a rotary joint is not written (laser work in a rotary \
             setup)",
        )),
    }
}

/// The IR's joint hints as (joint index, radians).
fn joint_hints(
    c: &MoveCtx<'_>,
    hints: &[pathcraft_ir::JointHint],
) -> Result<Vec<(usize, f64)>, PostError> {
    hints
        .iter()
        .map(|h| {
            c.chain
                .index(&h.joint)
                .map(|j| (j, pathcraft_geom::m::deg_to_rad(h.deg)))
        })
        .collect::<Option<_>>()
        .ok_or_else(|| {
            err(
                code::UNSUPPORTED_AXIS_MODE,
                "a joint hint names an axis the machine does not have",
            )
        })
}

/// How far (mm) the IR's `to` may lie from the tip `kin::fk` gives for the joint values after a
/// reorientation (the linear values kept, the joint turned): the round trip's agreement of
/// `kin::fk` and the oracle's (architecture §12.1).
const REORIENT_TOL: f64 = 1e-6;

/// A reorientation (architecture §12.1): the rotary joint turns the part so the tool axis is
/// `axis` in the workpiece frame, X, Y and Z stay, and the line is a `G0` with the rotary word
/// alone, written with Z on the clearance surface. The tip that rotary-only move leaves, through
/// the machine's kinematics, must be the IR's `to` within `REORIENT_TOL`, else the IR and the
/// machine disagree and the post returns an error before writing the line; it never moves the
/// linear axes to make up the difference. Nothing is written when the angle is the one the
/// controller has.
fn write_reorient(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    joints: &mut Joints,
    at: &mut Pose,
    axis: UnitVec3,
    hint: &[pathcraft_ir::JointHint],
    to: Vec3,
) -> Result<(), PostError> {
    let Some(r) = &c.rotary else {
        return Err(err(
            code::UNSUPPORTED_AXIS_MODE,
            "a reorientation needs a setup held by rotary workholding",
        ));
    };
    let hints = joint_hints(c, hint)?;
    let disagree = |detail: String| {
        err(
            code::INVALID_IR,
            format!(
                "the reorientation to {to} {detail}; a rotation moves no linear axis, so the \
                 program and the machine disagree"
            ),
        )
    };
    // The pose after the turn, solved through the machine's kinematics: its angle is the
    // rotation's, its linear values must be the ones the controller keeps.
    let solved = match pathcraft_kin::ik(c.chain, Pose::new(to, axis), joints, &hints) {
        Ok(s) => s,
        // The linear values stay within the travel, so one outside it is a different place.
        Err(pathcraft_kin::KinError::OutOfRange { joint, .. })
            if c.chain.index(&joint) != Some(r.index) =>
        {
            return Err(disagree(format!(
                "needs joint {joint} outside its travel, where the linear axes are not"
            )));
        }
        Err(e) => return Err(kin_error(e)),
    };
    let mut next = joints.clone();
    match (next.0.get_mut(r.index), solved.0.get(r.index)) {
        (Some(slot), Some(&angle)) => *slot = angle,
        _ => return Err(err(code::INVALID_IR, "no value for the rotary joint")),
    }
    let pose =
        pathcraft_kin::fk(c.chain, &next).map_err(|e| err(code::INVALID_IR, e.to_string()))?;
    // After the rotation's own checks (the angle's grid, the clearance), before its line; also
    // when the angle is the one written already, so no reorientation goes unchecked.
    let reaches = || {
        let off = (pose.p - to).length();
        if off <= REORIENT_TOL {
            return Ok(());
        }
        Err(disagree(format!(
            "is {off} mm from the tip the rotary-only move leaves through the machine's \
             kinematics ({})",
            pose.p
        )))
    };
    rotate_to(c, out, &next, false, &reaches)?;
    *joints = next;
    *at = pose;
    Ok(())
}

/// A `G0` with the rotary joint's word alone, to its angle in `joints` (`force` writes it even
/// when it is the word last written). The controller's Z must be at or above the clearance
/// height, where the tool is outside the clearance cylinder at every angle (D64).
fn rotate_to(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    joints: &Joints,
    force: bool,
    before_line: &dyn Fn() -> Result<(), PostError>,
) -> Result<(), PostError> {
    let Some(r) = &c.rotary else {
        return Err(err(code::INVALID_IR, "a rotary word in a table setup"));
    };
    let angle = joints
        .0
        .get(r.index)
        .copied()
        .ok_or_else(|| err(code::INVALID_IR, "no value for the rotary joint"))?;
    let word = angle_word(c.d, angle)?;
    if !force && out.last.get(&r.letter) == Some(&word) {
        // Nothing to write, but the caller's check still holds (the tip after a reorientation
        // that keeps the angle).
        return before_line();
    }
    let grid = |v: f64| rounded(v * c.k, c.dec);
    let on_surface = match (out.written('Z'), grid(c.safe_z)) {
        (Some(z), Some(safe)) => grid(z).is_some_and(|z| z >= safe),
        _ => false,
    };
    if !on_surface {
        return Err(err(
            code::INVALID_IR,
            format!(
                "the rotary axis {} would turn with Z below the clearance height {}: a rotation \
                 happens only on the clearance surface",
                r.letter, c.safe_z
            ),
        ));
    }
    before_line()?;
    out.last.insert(r.letter, word.clone());
    out.line(format!("G0 {}{word}", r.letter))
}

/// How far (degrees) an angle may lie from the grid of rotary words and still count as on it:
/// the round-off of an exact degree value carried through radians and back (about 1e-14° for
/// angles of a few turns), far below the 0.001° grid. An exact index angle (`angle_word`) and
/// an angle a Simultaneous block leaves (`simultaneous::on_grid`) are judged by it.
pub(crate) const ANGLE_GRID_TOL_DEG: f64 = 1e-7;

/// The rotary word of an angle (radians) in degrees with `decimals.deg` places. An angle off that
/// grid is an error naming the nearest angles on it: a rounded index angle would turn every cut
/// of the operation (architecture §12.1, "Exact index angles").
fn angle_word(d: &Dialect, angle: f64) -> Result<String, PostError> {
    let deg = angle * 180.0 / pathcraft_geom::m::PI;
    let dec = d.decimals.deg;
    let s = fmt_fixed(deg, dec).ok_or_else(|| err(code::INVALID_IR, "angle is not finite"))?;
    let on_grid = rounded(deg, dec).is_some_and(|r| (r - deg).abs() <= ANGLE_GRID_TOL_DEG);
    if !on_grid {
        let mut scale = 1.0;
        for _ in 0..dec {
            scale *= 10.0;
        }
        let below = fmt_fixed((deg * scale).floor() / scale, dec).unwrap_or_default();
        let above = fmt_fixed((deg * scale).ceil() / scale, dec).unwrap_or_default();
        return Err(err(
            code::UNSUPPORTED,
            format!(
                "the index angle {deg}° is not a multiple of the controller's resolution; the \
                 nearest angles it writes are {below}° and {above}°"
            ),
        ));
    }
    Ok(s)
}

/// A G0 to joint values `xyz`; nothing when it rounds to no change. `low_z` is the lower end of
/// the move in the workpiece frame (mm); `force_xy` writes X and Y even when they are the last
/// ones written (a file's first motion).
///
/// The rapid policy (gcode.md §1) is checked on the words as written: a line with an X or Y word
/// has no Z word, and is at or above the clearance height. A rapid that breaks it is an error and
/// writes nothing, whatever produced it.
///
/// `rotary` is the rotary word of a rapid in a `Simultaneous` block (its letter and value as
/// written). A line that changes it moves neither Z nor anything below the clearance height:
/// at or above the tangent height the whole tool is outside the clearance cylinder at every
/// angle, whatever the controller's order of the axes (D64, architecture §12.1).
fn rapid_to(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    xyz: [f64; 3],
    low_z: f64,
    force_xy: bool,
    rotary: Option<(char, String)>,
) -> Result<(), PostError> {
    let [x, y, z] = xyz;
    let moves_x = !out.same_as_written('X', x)?;
    let moves_y = !out.same_as_written('Y', y)?;
    let moves_xy = force_xy || moves_x || moves_y;
    let moves_z = !out.same_as_written('Z', z)?;
    let turn = rotary.filter(|(letter, word)| out.last.get(letter) != Some(word));
    if let Some((letter, _)) = &turn {
        let grid = |v: f64| rounded(v * c.k, c.dec);
        let on_surface = match (out.written('Z'), grid(c.safe_z)) {
            (Some(written), Some(safe)) => grid(written).is_some_and(|w| w >= safe),
            _ => false,
        };
        if moves_z || !on_surface {
            return Err(err(
                code::INVALID_IR,
                format!(
                    "a rapid would turn the rotary axis {letter} {}; a rapid turns it only with \
                     Z at or above the clearance height {}, and moves no Z while it turns",
                    if moves_z {
                        "and move along Z on one line".to_owned()
                    } else {
                        format!(
                            "with Z written at {}, below the clearance height",
                            out.written('Z')
                                .map_or("no value".to_owned(), |z| z.to_string())
                        )
                    },
                    c.safe_z
                ),
            ));
        }
    }
    if moves_xy && moves_z {
        return Err(err(
            code::INVALID_IR,
            "a rapid would move in XY and along Z on one line; a rapid moves only along Z, or \
             only in XY at the clearance height",
        ));
    }
    // A file's first XY move stays at the clearance height under any policy: where the
    // machine stands before it is unknown. Below it, a keep-down rapid moves along one axis
    // only (docs/gcode.md §1): the oracle sweeps it as its dog-leg box, which linking cleared
    // one leg at a time.
    let grid = |v: f64| rounded(v * c.k, c.dec);
    let at_safe = matches!((grid(low_z), grid(c.safe_z)), (Some(low), Some(safe)) if low >= safe);
    // A laser file's rapids cross at the highest focus height on their way (D161): linking
    // keeps the head clear of the material and fixtures under them, and the oracle judges each
    // over its dog-leg box (oracle.md §2b step 4), so X and Y may move together there.
    let laser = out.beam.is_some();
    if moves_xy && !at_safe && (!(c.keep_down || laser) || force_xy) {
        return Err(err(
            code::INVALID_IR,
            format!(
                "a rapid would move in XY at Z {low_z}, below the clearance height {}",
                c.safe_z
            ),
        ));
    }
    if moves_x && moves_y && !at_safe && !laser {
        return Err(err(
            code::INVALID_IR,
            format!(
                "a rapid would move in X and Y at once at Z {low_z}, below the clearance height \
                 {}; a keep-down rapid moves along one axis at a time",
                c.safe_z
            ),
        ));
    }
    let mut words = out.axes(&[('X', x), ('Y', y)], force_xy)?;
    words.push_str(&out.axes(&[('Z', z)], false)?);
    if let Some((letter, word)) = turn {
        words.push_str(&format!(" {letter}{word}"));
        out.last.insert(letter, word);
    }
    // A move that rounds to no change writes nothing; the tool does not move.
    if words.is_empty() {
        return Ok(());
    }
    out.dark_before_rapid()?;
    out.line(format!("G0{words}"))
}

/// A G1 to joint values `xyz` at feed `f`; nothing when it rounds to no change.
///
/// The feed limit follows the line as written, not the IR's exact move: a line with a Z word
/// that goes down and no X or Y word is a plunge for the machine (`max_plunge`), also when the
/// IR moved a little in XY and that rounded away.
fn feed_to(c: &MoveCtx<'_>, out: &mut Writer<'_>, f: f64, xyz: [f64; 3]) -> Result<(), PostError> {
    let [x, y, z] = xyz;
    let plunge =
        out.same_as_written('X', x)? && out.same_as_written('Y', y)? && out.below_written('Z', z);
    let s = c.feed(f, plunge)?;
    let words = out.axes(&[('X', xyz[0]), ('Y', xyz[1]), ('Z', xyz[2])], false)?;
    // A move that rounds to no change writes nothing; the tool does not move. Nothing written,
    // so neither is F: the next feed move must still write it.
    if words.is_empty() {
        return Ok(());
    }
    let fw = out.feed_word(s)?;
    let sw = out.s_word();
    out.line(format!("G1{words}{fw}{sw}"))
}

/// An IR arc in the workpiece frame: from `from` to `to` about `center`, turning about `normal`
/// (counter-clockwise when `ccw`), plus `turns` full turns. A start and end that coincide in the
/// arc plane mean a full turn, as in G-code.
struct WpArc {
    from: Vec3,
    to: Vec3,
    center: Vec3,
    normal: UnitVec3,
    ccw: bool,
    turns: u32,
}

impl WpArc {
    /// In-plane radius, the in-plane basis (towards the start, and a quarter turn on about the
    /// normal) and the total sweep.
    fn geometry(&self) -> (f64, Vec3, Vec3, f64) {
        let n = self.normal.get();
        let flat = |v: Vec3| v - n * v.dot(n);
        let u0 = flat(self.from - self.center);
        let r = u0.length();
        let u = u0 * (1.0 / r);
        let v = n.cross(u);
        let e = flat(self.to - self.center);
        let full = (e - u0).length() <= 1e-9;
        let a1 = pathcraft_geom::m::atan2(e.dot(v), e.dot(u));
        let sweep = arc::sweep_between(0.0, a1, self.ccw, full)
            + f64::from(self.turns) * 2.0 * pathcraft_geom::m::PI;
        (r, u, v, sweep)
    }

    /// The point at sweep fraction `t` (the exact end at 1).
    fn point(&self, t: f64) -> Vec3 {
        if t >= 1.0 {
            return self.to;
        }
        let n = self.normal.get();
        let (r, u, v, sweep) = self.geometry();
        let a = if self.ccw { sweep * t } else { -sweep * t };
        let c = self.center - n * (self.center - self.from).dot(n);
        let h = (self.to - self.from).dot(n) * t;
        c + u * (r * pathcraft_geom::m::cos(a)) + v * (r * pathcraft_geom::m::sin(a)) + n * h
    }
}

/// Writes an arc as G2/G3 pieces in the G17 plane (module `arc`), or as chords where the
/// dialect has no verified arcs, the arc is not in the controller's XY plane, its radius is
/// outside what the safe subset writes as an arc, or the controller's position is not known.
fn arc_to(
    c: &MoveCtx<'_>,
    out: &mut Writer<'_>,
    joints: &Joints,
    at: Pose,
    next: &Joints,
    a: &WpArc,
    f: f64,
) -> Result<(), PostError> {
    if let Some((plane, start)) = plane_arc(c, out, joints, at, next, a)? {
        let (k, dec) = (c.k, c.dec);
        let r = |v: f64| rounded(v * k, dec).map(|x| x / k);
        let mut step = 1.0;
        for _ in 0..dec {
            step /= 10.0;
        }
        let grid = arc::Grid {
            round: &r,
            step: step / k,
        };
        let pieces = arc::pieces(&plane, start, &grid).map_err(|m| err(code::UNSUPPORTED, m))?;
        let s = c.feed(f, false)?;
        let (fx, fy, fz) = (c.ix, c.iy, c.iz);
        for p in pieces {
            match p {
                arc::Piece::Arc {
                    to,
                    ij,
                    ccw,
                    radius,
                    center,
                    start_angle,
                    sweep,
                } => {
                    c.check_travel(fx, to[0])?;
                    c.check_travel(fy, to[1])?;
                    c.check_travel(fz, to[2])?;
                    for e in arc::extremes(center, radius, start_angle, sweep, ccw) {
                        c.check_travel(fx, e[0])?;
                        c.check_travel(fy, e[1])?;
                    }
                    let xy = out.axes(&[('X', to[0]), ('Y', to[1])], true)?;
                    let z = out.axes(&[('Z', to[2])], false)?;
                    let ijw = |v: f64| {
                        fmt_fixed(v * k, dec)
                            .ok_or_else(|| err(code::INVALID_IR, "arc centre is not finite"))
                    };
                    let (i, j) = (ijw(ij[0])?, ijw(ij[1])?);
                    let g = if ccw { "G3" } else { "G2" };
                    let fw = out.feed_word(s.clone())?;
                    let sw = out.s_word();
                    out.line(format!("{g}{xy}{z} I{i} J{j}{fw}{sw}"))?;
                }
                arc::Piece::Line { to } => {
                    c.check_travel(fx, to[0])?;
                    c.check_travel(fy, to[1])?;
                    c.check_travel(fz, to[2])?;
                    feed_to(c, out, f, to)?;
                }
            }
        }
        return Ok(());
    }
    // Chords in the workpiece frame, through inverse kinematics.
    let (r, _, _, sweep) = a.geometry();
    let step = if arc::SAGITTA >= r {
        arc::MAX_SWEEP
    } else {
        2.0 * pathcraft_geom::m::acos(1.0 - arc::SAGITTA / r)
    };
    let n = (sweep / step).ceil().max(1.0);
    if !(n.is_finite() && n <= arc::MAX_PIECES as f64) {
        return Err(err(code::UNSUPPORTED, "the arc needs too many chords"));
    }
    let n = n as usize;
    let mut prev = joints.clone();
    for i in 1..=n {
        let p = a.point(i as f64 / n as f64);
        let j = c.ik(Pose::new(p, at.axis), &prev, &[])?;
        feed_to(c, out, f, c.xyz(&j))?;
        prev = j;
    }
    Ok(())
}

/// The arc in the controller's XY plane and the written start, when it can be written as G2/G3
/// (G17 only, gcode.md §1): `None` means chords.
fn plane_arc(
    c: &MoveCtx<'_>,
    out: &Writer<'_>,
    joints: &Joints,
    at: Pose,
    next: &Joints,
    a: &WpArc,
) -> Result<Option<(arc::PlaneArc, [f64; 3])>, PostError> {
    if !c.d.arcs {
        return Ok(None);
    }
    let (Some(wx), Some(wy), Some(wz)) = (out.written('X'), out.written('Y'), out.written('Z'))
    else {
        return Ok(None);
    };
    let here = c.ik(at, joints, &[])?;
    let Some(d) = c.frame(&here) else {
        return Ok(None);
    };
    let to_joint = |w: Vec3| Vec3::new(d[0].dot(w), d[1].dot(w), d[2].dot(w));
    let n = to_joint(a.normal.get());
    if n.x.abs() > 1e-9 || n.y.abs() > 1e-9 {
        return Ok(None); // not in the G17 plane
    }
    let det = d[0].dot(d[1].cross(d[2]));
    let ccw = a.ccw ^ (n.z < 0.0) ^ (det < 0.0);
    let s = c.xyz(&here);
    let e = c.xyz(next);
    let cj = to_joint(a.center - a.from);
    let center = [s[0] + cj.x, s[1] + cj.y];
    let (r, _, _, sweep) = a.geometry();
    if !(arc::MIN_RADIUS..=arc::MAX_RADIUS).contains(&r) {
        return Ok(None);
    }
    let start_angle = pathcraft_geom::m::atan2(s[1] - center[1], s[0] - center[0]);
    Ok(Some((
        arc::PlaneArc {
            center,
            radius: r,
            start_angle,
            sweep,
            ccw,
            z0: s[2],
            end: e,
        },
        [wx, wy, wz],
    )))
}

#[cfg(test)]
mod tests;
