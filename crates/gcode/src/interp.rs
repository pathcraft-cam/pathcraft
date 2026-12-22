//! Modal interpreter: blocks to canonical events in joint space.
//!
//! Source: T. Kramer, F. Proctor, E. Messina, "The NIST RS274NGC Interpreter – Version 3",
//! NISTIR 6556 (2000): §3.4 (modal groups), §3.5 (G codes, including §3.5.3 arcs in centre and
//! radius format), §3.6 (M codes), §3.8 (order of execution); the rules and their tags in
//! docs/gcode.md §4–6.

use crate::diag::Diagnostic;
use crate::diag::Sink;
use crate::diag::code;
use crate::event::Distance;
use crate::event::EndKind;
use crate::event::Event;
use crate::event::EventKind;
use crate::event::FeedMode;
use crate::event::Joints;
use crate::event::Mode;
use crate::event::PathControl;
use crate::event::Plane;
use crate::event::SpindleDir;
use crate::event::StopKind;
use crate::lexer::Block;
use crate::lexer::CommentKind;
use crate::lexer::Lines;
use crate::lexer::Percent;
use crate::lexer::has_code;
use crate::lexer::lex_line;
use crate::profile::Limits;
use crate::profile::Machine;
use crate::profile::Profile;
use crate::profile::Units;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;

/// The interpreted program.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub events: Vec<Event>,
    pub warnings: Vec<Diagnostic>,
    /// Per linear axis (X, Y, Z): the index in `events` of the first motion that sets the axis
    /// to a programmed place (an axis word in absolute distance mode, or under G53), `None` when
    /// the program has none. Before that event the axis is where [`Machine::start`] put it plus
    /// what incremental words added: the reader's assumption, not the program's statement. From
    /// it on, the axis no longer depends on the start.
    pub axis_set: [Option<usize>; 3],
    /// Per rotary axis (A, B, C): the index in `events` of the first motion that sets it to a
    /// programmed angle (a word in absolute distance mode), `None` when the program has none.
    /// Before it the angle is [`Machine::start`]'s, the reader's assumption: a rotary joint may
    /// stand anywhere when a file starts (D66).
    pub rotary_set: [Option<usize>; 3],
}

/// Reads G-code text: lexes and interprets every line up to M2/M30 or the closing `%`. The
/// first error ends the read; warnings are returned with the program.
///
/// It is [`Reader`] run over every line, then [`Reader::finish`].
pub fn read(
    text: &[u8],
    profile: &Profile,
    machine: &Machine,
    limits: &Limits,
) -> Result<Program, Diagnostic> {
    let mut r = Reader::new(text, profile, machine, limits)?;
    while r.next_line()?.is_some() {}
    r.finish()
}

/// [`read`] one line at a time. Lines are read forward only and nothing a line gives depends
/// on the lines after it, so the reader after its first `n` lines holds exactly what [`read`]
/// holds there: [`read`] of the text cut after line `n` is `Err` when one of those lines failed
/// or [`Reader::check_end`] fails, and otherwise has the events [`Reader::events`] has.
pub struct Reader<'a> {
    lines: Lines<'a>,
    pct: Percent,
    it: Interp<'a>,
    sink: Sink,
    profile: &'a Profile,
    limits: &'a Limits,
    after_end_warned: bool,
    /// The read failed (at the line [`Reader::line`] names): no further lines are read.
    failed: bool,
}

impl<'a> Reader<'a> {
    /// A reader before the first line; `Err` where [`read`] fails before reading any line
    /// (an invalid profile or machine).
    pub fn new(
        text: &'a [u8],
        profile: &'a Profile,
        machine: &'a Machine,
        limits: &'a Limits,
    ) -> Result<Self, Diagnostic> {
        check_args(profile, machine)?;
        Ok(Reader {
            lines: Lines::new(text, limits.max_lines),
            pct: Percent::default(),
            it: Interp::new(profile, machine, limits),
            sink: Sink::new(limits.max_warnings),
            profile,
            limits,
            after_end_warned: false,
            failed: false,
        })
    }

    /// Reads the next line: its number, `None` at the end of the text, or the error that ends
    /// the read (every later call then returns `None`).
    pub fn next_line(&mut self) -> Result<Option<usize>, Diagnostic> {
        if self.failed {
            return Ok(None);
        }
        let r = self.step();
        if r.is_err() {
            self.failed = true;
        }
        r
    }

    fn step(&mut self) -> Result<Option<usize>, Diagnostic> {
        let Some(item) = self.lines.next() else {
            return Ok(None);
        };
        let (line, bytes) = item?;
        if !self
            .pct
            .on_line(line, bytes, self.profile, &mut self.sink)?
        {
            return Ok(Some(line));
        }
        if self.it.ended {
            // Blank lines and comments after the end say nothing. Words do: the reader stops
            // at M2/M30, but a sender that streams on sends them, so the warning marks text
            // that was not verified (the oracle blocks on it, oracle.md §2 step 1).
            if !self.after_end_warned && has_code(bytes, self.profile.paren_comments) {
                self.after_end_warned = true;
                self.sink.push(Diagnostic::new(
                    code::W_AFTEREND,
                    line,
                    1,
                    "words after M2/M30 are not read",
                ));
            }
            return Ok(Some(line));
        }
        let block = lex_line(bytes, line, self.profile, self.limits, &mut self.sink)?;
        self.it.block(&block, &mut self.sink)?;
        Ok(Some(line))
    }

    /// The number of the last line read or attempted (0 before the first).
    pub fn line(&self) -> usize {
        self.lines.line()
    }

    /// The events of the lines read so far.
    pub fn events(&self) -> &[Event] {
        &self.it.events
    }

    /// [`Program::axis_set`] of the lines read so far.
    pub fn axis_set(&self) -> [Option<usize>; 3] {
        self.it.axis_set
    }

    /// [`Program::rotary_set`] of the lines read so far.
    pub fn rotary_set(&self) -> [Option<usize>; 3] {
        self.it.rotary_set
    }

    /// The check [`read`] makes at the end of the text, as if the text ended here: an opening
    /// `%` without its closing `%` is an error, and so is a program without an end word where
    /// the profile requires one (`end_required`).
    pub fn check_end(&self) -> Result<(), Diagnostic> {
        self.pct.finish()?;
        if self.profile.end_required && !self.it.ended {
            return Err(Diagnostic::new(
                code::E_UNSUPPORTED,
                self.lines.line(),
                1,
                format!(
                    "the program ends without a program end word: whether a file may end so \
                     is not decided for {}",
                    self.profile.id
                ),
            ));
        }
        Ok(())
    }

    /// The program read so far, as [`read`] of the text cut here returns it: the end-of-text
    /// check, then the events and warnings.
    pub fn finish(self) -> Result<Program, Diagnostic> {
        self.check_end()?;
        Ok(Program {
            axis_set: self.it.axis_set,
            rotary_set: self.it.rotary_set,
            events: self.it.events,
            warnings: self.sink.finish(),
        })
    }
}

fn check_args(profile: &Profile, machine: &Machine) -> Result<(), Diagnostic> {
    let bad = |msg: &str| Err(Diagnostic::new(code::E_VALUE, 0, 0, msg));
    let tol_ok = |t: f64| t.is_finite() && t > 0.0;
    if !tol_ok(profile.arc_tol_mm) || !tol_ok(profile.arc_tol_inch) {
        return bad("profile arc tolerance must be finite and > 0");
    }
    if !machine.start.is_finite() || machine.start.xyz.dot(machine.start.xyz) > MAX_POS * MAX_POS {
        return bad("machine start position must be finite and within 1e9");
    }
    if machine.wcs_origin.is_some_and(|o| !o.is_finite()) {
        return bad("machine WCS origin must be finite");
    }
    Ok(())
}

/// Largest coordinate magnitude a position may reach (incremental moves accumulate).
const MAX_POS: f64 = 1e12;

// Modal groups (gcode.md §4). Indices into `Cls::g` and `Cls::m`.
const G_NONMODAL: usize = 0;
const G_MOTION: usize = 1;
const G_PLANE: usize = 2;
const G_DIST: usize = 3;
const G_ARCDIST: usize = 4;
const G_FEED: usize = 5;
const G_UNITS: usize = 6;
const G_COMP: usize = 7;
const G_TLO: usize = 8;
const G_RETURN: usize = 9;
const G_WCS: usize = 10;
const G_PATH: usize = 11;
const NG: usize = 12;

const M_STOP: usize = 0;
const M_TOOL: usize = 1;
const M_SPINDLE: usize = 2;
const M_COOLANT: usize = 3;
const M_OVERRIDE: usize = 4;
const NM: usize = 5;

/// G codes are kept in tenths: G91.1 = 911.
fn g_group(t: u16) -> Option<usize> {
    Some(match t {
        40 | 100 | 280 | 281 | 300 | 301 | 530 | 920..=923 => G_NONMODAL,
        0 | 10 | 20 | 30 | 382..=385 | 730 => G_MOTION,
        800..=890 if t.is_multiple_of(10) => G_MOTION,
        170 | 180 | 190 => G_PLANE,
        900 | 910 => G_DIST,
        901 | 911 => G_ARCDIST,
        930 | 940 | 950 => G_FEED,
        200 | 210 => G_UNITS,
        400 | 410 | 420 | 411 | 421 => G_COMP,
        430 | 431 | 432 | 490 => G_TLO,
        980 | 990 => G_RETURN,
        540 | 550 | 560 | 570 | 580 | 590 | 591 | 592 | 593 => G_WCS,
        610 | 611 | 640 => G_PATH,
        _ => return None,
    })
}

fn m_group(t: u16) -> Option<usize> {
    if !t.is_multiple_of(10) {
        return None;
    }
    Some(match t / 10 {
        0 | 1 | 2 | 30 | 60 => M_STOP,
        6 => M_TOOL,
        3..=5 => M_SPINDLE,
        7..=9 => M_COOLANT,
        48 | 49 => M_OVERRIDE,
        _ => return None,
    })
}

/// `G`/`M` value in tenths, if it is within 1e-4 of a code with one decimal (gcode.md §3).
fn tenths(v: f64) -> Option<u16> {
    if !(0.0..=1000.0).contains(&v) {
        return None;
    }
    let t = (v * 10.0).round();
    ((v * 10.0 - t).abs() <= 1e-3).then_some(t as u16)
}

fn show(prefix: char, t: u16) -> String {
    if t.is_multiple_of(10) {
        format!("{prefix}{}", t / 10)
    } else {
        format!("{prefix}{}.{}", t / 10, t % 10)
    }
}

/// An integer-valued word (within 1e-4 of a non-negative integer, gcode.md §3).
fn int_word(v: f64) -> Option<u32> {
    let r = v.round();
    ((v - r).abs() <= 1e-4 && (0.0..=1e9).contains(&r)).then_some(r as u32)
}

fn letter_index(l: u8) -> usize {
    usize::from(l.saturating_sub(b'A')).min(25)
}

/// A block's words sorted by modal group and letter.
struct Cls {
    g: [Option<(u16, usize)>; NG],
    m: [Option<(u16, usize)>; NM],
    m7m8: bool,
    words: [Option<(f64, usize)>; 26],
    used: u32,
}

impl Cls {
    fn has(&self, l: u8) -> bool {
        self.words.get(letter_index(l)).is_some_and(Option::is_some)
    }

    fn col(&self, l: u8) -> usize {
        self.words
            .get(letter_index(l))
            .copied()
            .flatten()
            .map_or(1, |w| w.1)
    }

    /// The word's value, marking it used.
    fn take(&mut self, l: u8) -> Option<(f64, usize)> {
        let i = letter_index(l);
        let w = self.words.get(i).copied().flatten();
        if w.is_some() {
            self.used |= 1 << i;
        }
        w
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Rapid,
    Linear,
    Arc { ccw: bool },
}

struct Interp<'a> {
    profile: &'a Profile,
    machine: &'a Machine,
    limits: &'a Limits,
    events: Vec<Event>,
    ended: bool,
    motion: Option<Motion>,
    plane: Plane,
    distance: Distance,
    arc_distance: Distance,
    arc_mode_set: bool,
    feed_mode: FeedMode,
    units: Units,
    units_set: bool,
    wcs: u8,
    /// F as programmed, in the units of the moment it is used.
    feed: Option<f64>,
    speed: f64,
    spindle: SpindleDir,
    tool: Option<u32>,
    /// The tool the last M6 loaded.
    loaded: Option<u32>,
    /// The H word of an active `G43 H<n>` and its column (always the loaded tool, or an error).
    tlo: Option<(u32, usize)>,
    flood: bool,
    mist: bool,
    pos: Joints,
    /// [`Program::axis_set`] so far.
    axis_set: [Option<usize>; 3],
    /// [`Program::rotary_set`] so far.
    rotary_set: [Option<usize>; 3],
    /// The line of a G28/G30 move: the position since then is controller state.
    pos_lost: Option<usize>,
    moved: bool,
    warned_nounits: bool,
    warned_noarcmode: bool,
}

const LINEAR: [u8; 3] = *b"XYZ";
const ROTARY: [u8; 3] = *b"ABC";
const OFFSETS: [u8; 3] = *b"IJK";

fn axis(v: Vec3, i: usize) -> f64 {
    match i {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn with_axis(v: Vec3, i: usize, x: f64) -> Vec3 {
    match i {
        0 => Vec3::new(x, v.y, v.z),
        1 => Vec3::new(v.x, x, v.z),
        _ => Vec3::new(v.x, v.y, x),
    }
}

fn rotary(j: &Joints, i: usize) -> Option<f64> {
    match i {
        0 => j.a,
        1 => j.b,
        _ => j.c,
    }
}

fn set_rotary(j: &mut Joints, i: usize, v: f64) {
    match i {
        0 => j.a = Some(v),
        1 => j.b = Some(v),
        _ => j.c = Some(v),
    }
}

impl<'a> Interp<'a> {
    fn new(profile: &'a Profile, machine: &'a Machine, limits: &'a Limits) -> Self {
        Interp {
            profile,
            machine,
            limits,
            events: Vec::new(),
            ended: false,
            motion: None,
            plane: Plane::Xy,
            distance: Distance::Absolute,
            arc_distance: Distance::Incremental,
            arc_mode_set: false,
            feed_mode: FeedMode::PerMinute,
            units: profile.default_units,
            units_set: false,
            wcs: 1,
            feed: None,
            speed: 0.0,
            spindle: SpindleDir::Off,
            tool: None,
            loaded: None,
            tlo: None,
            flood: false,
            mist: false,
            pos: machine.start,
            axis_set: [None; 3],
            rotary_set: [None; 3],
            pos_lost: None,
            moved: false,
            warned_nounits: false,
            warned_noarcmode: false,
        }
    }

    fn emit(&mut self, kind: EventKind, line: usize, column: usize) -> Result<(), Diagnostic> {
        if self.events.len() >= self.limits.max_events {
            return Err(Diagnostic::new(
                code::E_LIMIT,
                line,
                column,
                format!("more than {} events", self.limits.max_events),
            ));
        }
        // Growing the vector may fail where memory is short, below the cap too: an error like
        // the cap's, never an abort.
        if self.events.try_reserve(1).is_err() {
            return Err(Diagnostic::new(
                code::E_LIMIT,
                line,
                column,
                format!(
                    "out of memory after {} events ({} bytes each)",
                    self.events.len(),
                    std::mem::size_of::<Event>()
                ),
            ));
        }
        self.events.push(Event { kind, line, column });
        Ok(())
    }

    fn classify(&self, b: &Block, sink: &mut Sink) -> Result<Cls, Diagnostic> {
        let line = b.line;
        let err = |c: &'static str, col: usize, msg: String| Diagnostic::new(c, line, col, msg);
        let p = self.profile;
        let mut cls = Cls {
            g: [None; NG],
            m: [None; NM],
            m7m8: false,
            words: [None; 26],
            used: 0,
        };
        let mut m_count = 0usize;
        for w in &b.words {
            let col = w.column;
            match w.letter {
                b'G' => {
                    let t = tenths(w.value)
                        .filter(|&t| g_group(t).is_some())
                        .ok_or_else(|| {
                            err(
                                code::E_UNSUPPORTED,
                                col,
                                format!("unknown G code G{}", w.value),
                            )
                        })?;
                    check_g(t, p).map_err(|(c, msg)| err(c, col, msg))?;
                    let grp = g_group(t).unwrap_or(G_NONMODAL);
                    let slot = cls.g.get_mut(grp).ok_or_else(|| {
                        err(code::E_UNSUPPORTED, col, "internal: bad group".to_owned())
                    })?;
                    if let Some((other, _)) = *slot {
                        return Err(err(
                            code::E_DUPWORD,
                            col,
                            format!(
                                "{} and {} are in the same modal group",
                                show('G', other),
                                show('G', t)
                            ),
                        ));
                    }
                    *slot = Some((t, col));
                }
                b'M' => {
                    m_count += 1;
                    if m_count > 4 {
                        return Err(err(
                            code::E_DUPWORD,
                            col,
                            "more than 4 M words in one block".to_owned(),
                        ));
                    }
                    let t = tenths(w.value)
                        .filter(|&t| m_group(t).is_some())
                        .ok_or_else(|| {
                            err(
                                code::E_UNSUPPORTED,
                                col,
                                format!("unknown M code M{}", w.value),
                            )
                        })?;
                    check_m(t, p).map_err(|(c, msg)| err(c, col, msg))?;
                    let grp = m_group(t).unwrap_or(M_STOP);
                    let slot = cls.m.get_mut(grp).ok_or_else(|| {
                        err(code::E_UNSUPPORTED, col, "internal: bad group".to_owned())
                    })?;
                    match *slot {
                        None => *slot = Some((t, col)),
                        Some((o, _)) if !cls.m7m8 && (o == 70 && t == 80 || o == 80 && t == 70) => {
                            cls.m7m8 = true;
                            sink.push(err(
                                code::W_M7M8,
                                col,
                                "M7 and M8 on one line (both coolants on)".to_owned(),
                            ));
                        }
                        Some((other, _)) => {
                            return Err(err(
                                code::E_DUPWORD,
                                col,
                                format!(
                                    "{} and {} are in the same modal group",
                                    show('M', other),
                                    show('M', t)
                                ),
                            ));
                        }
                    }
                }
                l => {
                    let slot = cls
                        .words
                        .get_mut(letter_index(l))
                        .ok_or_else(|| err(code::E_WORD, col, "internal: bad letter".to_owned()))?;
                    if slot.is_some() {
                        return Err(err(
                            code::E_DUPWORD,
                            col,
                            format!("{} twice in one block", l as char),
                        ));
                    }
                    *slot = Some((w.value, col));
                }
            }
        }
        // Axis words for axes the machine lacks (architecture §12, oracle.md §2 step 1).
        for (i, &l) in ROTARY.iter().enumerate() {
            if cls.has(l) && rotary(&self.machine.start, i).is_none() {
                return Err(err(
                    code::UNSUPPORTED_AXIS_MODE,
                    cls.col(l),
                    format!(
                        "{} word, but the machine has no {} axis",
                        l as char, l as char
                    ),
                ));
            }
        }
        for l in *b"UVW" {
            if cls.has(l) {
                if p.strict {
                    return Err(err(
                        code::UNSUPPORTED_AXIS_MODE,
                        cls.col(l),
                        format!("{} word: U/V/W axes are not supported", l as char),
                    ));
                }
                sink.push(err(
                    code::W_UVW,
                    cls.col(l),
                    format!("{} word ignored: U/V/W axes are not supported", l as char),
                ));
                cls.take(l);
            }
        }
        // NIST §3.4: group 0 and group 1 on one line, both using axis words.
        let axis_words = LINEAR.iter().chain(&ROTARY).any(|&l| cls.has(l));
        if let (Some((g0, col)), Some(_)) = (cls.g[G_NONMODAL], cls.g[G_MOTION])
            && matches!(g0, 280 | 300)
            && axis_words
        {
            return Err(err(
                code::E_G0G1,
                col,
                format!(
                    "{} and a motion code on one line both use the axis words",
                    show('G', g0)
                ),
            ));
        }
        Ok(cls)
    }

    fn block(&mut self, b: &Block, sink: &mut Sink) -> Result<(), Diagnostic> {
        let line = b.line;
        let err = |c: &'static str, col: usize, msg: String| Diagnostic::new(c, line, col, msg);
        let mut cls = self.classify(b, sink)?;

        // 1. Comments: (MSG, …) becomes a message.
        for c in &b.comments {
            let t = c.text.trim_start();
            let rest = if !self.profile.paren_comments {
                // `MSG,` is the form of a comment in parentheses (NIST §3.3.4): a profile
                // without them has no documented message.
                None
            } else if self.profile.msg_any_separator && c.kind == CommentKind::Paren {
                // FluidNC: `MSG` and the character after it, whatever it is, in a comment in
                // parentheses (FNC-G).
                t.get(..3)
                    .filter(|s| s.eq_ignore_ascii_case("MSG"))
                    .and_then(|_| t.get(3..))
                    .and_then(|r| r.chars().next().and_then(|c| r.get(c.len_utf8()..)))
            } else {
                t.get(..4)
                    .filter(|s| s.eq_ignore_ascii_case("MSG,"))
                    .and_then(|_| t.get(4..))
            };
            if let Some(rest) = rest {
                let msg = rest.trim().to_owned();
                self.emit(EventKind::Message(msg), line, c.column)?;
            }
        }
        // 2. Feed mode. Changing it forgets F, so a feed move needs a new F (LC-G).
        if let Some((t, col)) = cls.g[G_FEED] {
            let fm = match t {
                930 => FeedMode::InverseTime,
                950 => FeedMode::PerRevolution,
                _ => FeedMode::PerMinute,
            };
            if fm != self.feed_mode {
                self.feed = None;
            }
            self.feed_mode = fm;
            self.emit(EventKind::Mode(Mode::FeedMode(fm)), line, col)?;
        }
        // 3. F.
        let block_f = cls.take(b'F');
        if let Some((f, col)) = block_f {
            if f < 0.0 {
                return Err(err(code::E_VALUE, col, "negative feed".to_owned()));
            }
            if !self.profile.f_any_block
                && !cls.g[G_MOTION].is_some_and(|g| matches!(g.0, 10 | 20 | 30))
            {
                return Err(err(
                    code::E_UNSUPPORTED,
                    col,
                    format!(
                        "F in a block without G1, G2 or G3: whether G0 and G1 share one feed \
                         value is not documented ({})",
                        self.profile.id
                    ),
                ));
            }
            self.feed = Some(f);
        }
        // 4. S.
        if let Some((s, col)) = cls.take(b'S') {
            if s < 0.0 {
                return Err(err(code::E_VALUE, col, "negative spindle speed".to_owned()));
            }
            self.speed = s;
            if self.spindle != SpindleDir::Off && cls.m[M_SPINDLE].is_none() {
                let dir = self.spindle;
                self.emit(EventKind::Spindle { rpm: s, dir }, line, col)?;
            }
        }
        // 5. T.
        if let Some((t, col)) = cls.take(b'T') {
            if !self.profile.t_word {
                return Err(err(
                    code::E_UNSUPPORTED,
                    col,
                    format!(
                        "T: not a tool selection the reader can judge on {}",
                        self.profile.id
                    ),
                ));
            }
            let t = int_word(t).ok_or_else(|| {
                err(
                    code::E_VALUE,
                    col,
                    "T must be a non-negative integer".to_owned(),
                )
            })?;
            self.tool = Some(t);
        }
        // 6. M6.
        if let Some((_, col)) = cls.m[M_TOOL] {
            let t = self.tool.ok_or_else(|| {
                err(
                    code::E_VALUE,
                    col,
                    "M6 without a selected tool (T)".to_owned(),
                )
            })?;
            self.loaded = Some(t);
            self.emit(EventKind::ToolChange { t }, line, col)?;
            if self.profile.m6_clears_speed {
                self.speed = 0.0;
                if self.spindle != SpindleDir::Off {
                    let dir = self.spindle;
                    self.emit(EventKind::Spindle { rpm: 0.0, dir }, line, col)?;
                }
            }
        }
        // 7. Spindle.
        if let Some((t, col)) = cls.m[M_SPINDLE] {
            let dir = match t {
                30 => SpindleDir::Cw,
                40 => SpindleDir::Ccw,
                _ => SpindleDir::Off,
            };
            if self.profile.laser && dir == SpindleDir::Cw {
                sink.push(err(
                    code::W_LASERM3,
                    col,
                    "M3 in laser mode: constant power keeps the beam burning while the machine stands still or slows down; laser programs use M4 (dynamic power)".to_owned(),
                ));
            }
            self.spindle = dir;
            let rpm = if dir == SpindleDir::Off {
                0.0
            } else {
                self.speed
            };
            self.emit(EventKind::Spindle { rpm, dir }, line, col)?;
        }
        // 8. Coolant.
        if let Some((t, col)) = cls.m[M_COOLANT] {
            match t {
                70 => self.mist = true,
                80 => self.flood = true,
                _ => {
                    self.mist = false;
                    self.flood = false;
                }
            }
            if cls.m7m8 {
                self.mist = true;
                self.flood = true;
            }
            let (flood, mist) = (self.flood, self.mist);
            self.emit(EventKind::Coolant { flood, mist }, line, col)?;
        }
        // 10. Dwell.
        if let Some((40, col)) = cls.g[G_NONMODAL] {
            if cls.g[G_PATH].is_some_and(|g| g.0 == 640) {
                return Err(err(
                    code::E_DUPWORD,
                    col,
                    "G4 and G64 on one line would share the P word".to_owned(),
                ));
            }
            let (p, _) = cls
                .take(b'P')
                .ok_or_else(|| err(code::E_VALUE, col, "G4 without P (seconds)".to_owned()))?;
            if p < 0.0 {
                return Err(err(code::E_VALUE, col, "negative dwell".to_owned()));
            }
            self.emit(EventKind::Dwell { seconds: p }, line, col)?;
        }
        // 11. Plane.
        if let Some((t, col)) = cls.g[G_PLANE] {
            self.plane = match t {
                180 => Plane::Zx,
                190 => Plane::Yz,
                _ => Plane::Xy,
            };
            self.emit(EventKind::Mode(Mode::Plane(self.plane)), line, col)?;
        }
        // 12. Units: they apply to the coordinates of this same line.
        if let Some((t, col)) = cls.g[G_UNITS] {
            let u = if t == 200 { Units::Inch } else { Units::Mm };
            if u != self.units && self.moved && self.profile.strict {
                return Err(err(
                    code::E_UNITS_MID,
                    col,
                    "units changed after motion".to_owned(),
                ));
            }
            // A stored F has no single meaning across a units change: a controller that
            // converts F where the word stands keeps its old value, one that converts where
            // the feed is used rescales it (25.4 times apart; issue #232). The reader does not
            // choose: the program must state F again after the units, on a later line.
            if u != self.units && self.feed.is_some() {
                return Err(err(
                    code::E_UNITS_MID,
                    col,
                    "units changed while a feed rate is set: controllers differ on whether the \
                     stored F is converted; set F after G20/G21"
                        .to_owned(),
                ));
            }
            self.units = u;
            self.units_set = true;
            self.emit(EventKind::Mode(Mode::Units(u)), line, col)?;
        }
        // 13, 14. G40, G49 (the others are rejected in `check_g`).
        if let Some((_, col)) = cls.g[G_COMP] {
            self.emit(EventKind::Mode(Mode::CutterCompOff), line, col)?;
        }
        if let Some((t, col)) = cls.g[G_TLO] {
            if t == 430 {
                let h = self.g43(&mut cls, line, col)?;
                self.tlo = Some((h, col));
                self.emit(EventKind::Mode(Mode::ToolLengthOffset { h }), line, col)?;
            } else {
                self.tlo = None;
                self.emit(EventKind::Mode(Mode::ToolLengthOffsetOff), line, col)?;
            }
        }
        // An M6 under an active G43 H<n> (6 runs before 14): the offset of tool n would apply
        // to another tool, so the block must state G43 H<new tool> or G49 itself.
        if let (Some((h, _)), Some((_, col))) = (self.tlo, cls.m[M_TOOL])
            && self.loaded != Some(h)
        {
            return Err(err(
                code::E_UNSUPPORTED,
                col,
                format!(
                    "M6 loads tool {} while G43 H{h} is active: the controller would apply the \
                     length of tool {h} to it; put G43 H<new tool> or G49 on the same line",
                    self.loaded
                        .map_or_else(|| "?".to_owned(), |t| t.to_string())
                ),
            ));
        }
        // 15. WCS. After motion the position in the new WCS is unknown to the reader.
        if let Some((t, col)) = cls.g[G_WCS] {
            let idx = match t {
                591 => 7,
                592 => 8,
                593 => 9,
                _ => u8::try_from(t / 10 - 53).unwrap_or(1),
            };
            if idx != self.wcs && self.moved {
                return Err(err(
                    code::E_WCS_MID,
                    col,
                    "WCS changed after motion: the position in the new WCS is unknown".to_owned(),
                ));
            }
            self.wcs = idx;
            self.emit(EventKind::Mode(Mode::Wcs(idx)), line, col)?;
        }
        // 16. Path control.
        if let Some((t, col)) = cls.g[G_PATH] {
            let pc = match t {
                610 => PathControl::ExactPath,
                611 => PathControl::ExactStop,
                _ => PathControl::Blend {
                    p: cls.take(b'P').map(|p| p.0 * self.units.to_mm()),
                },
            };
            // G61 where the profile documents it as exact path: the cut path is the programmed
            // path (D29). Everything else depends on the controller's configuration.
            if !(pc == PathControl::ExactPath && self.profile.g61_exact_path) {
                sink.push(err(
                    code::W_PATHCTL,
                    col,
                    format!(
                        "{}: how the controller follows the path depends on its configuration",
                        show('G', t)
                    ),
                ));
            }
            self.emit(EventKind::Mode(Mode::PathControl(pc)), line, col)?;
        }
        // 17. Distance modes.
        if let Some((t, col)) = cls.g[G_DIST] {
            self.distance = if t == 910 {
                Distance::Incremental
            } else {
                Distance::Absolute
            };
            self.emit(EventKind::Mode(Mode::Distance(self.distance)), line, col)?;
        }
        if let Some((t, col)) = cls.g[G_ARCDIST] {
            self.arc_distance = if t == 911 {
                Distance::Incremental
            } else {
                Distance::Absolute
            };
            self.arc_mode_set = true;
            self.emit(
                EventKind::Mode(Mode::ArcDistance(self.arc_distance)),
                line,
                col,
            )?;
        }
        // 18. Return mode.
        if let Some((t, col)) = cls.g[G_RETURN] {
            self.emit(EventKind::Mode(Mode::ReturnToInitial(t == 980)), line, col)?;
        }
        // 19. Reference positions.
        if let Some((t, col)) = cls.g[G_NONMODAL] {
            match t {
                281 | 301 => {
                    sink.push(err(
                        code::W_G28,
                        col,
                        format!("{}: semantics differ between controllers", show('G', t)),
                    ));
                    let slot = if t == 281 { 28 } else { 30 };
                    self.emit(EventKind::StoreReference { slot }, line, col)?;
                }
                280 | 300 => {
                    // Owner decision (2026-10-23): W-G28, which the oracle blocks on (oracle.md
                    // §2). The move to the intermediate point is known and emitted; the move on to
                    // the stored position is not, so the position is lost from here on.
                    sink.push(err(
                        code::W_G28,
                        col,
                        format!(
                            "{} moves to a position stored in the controller, which the reader \
                             cannot know; its semantics differ between controllers",
                            show('G', t)
                        ),
                    ));
                    if let Some(at) = self.pos_lost {
                        return Err(err(
                            code::E_REFPOS,
                            col,
                            format!(
                                "{} after the G28/G30 on line {at}: the start is unknown",
                                show('G', t)
                            ),
                        ));
                    }
                    let has_axis = LINEAR.iter().chain(&ROTARY).any(|&l| cls.has(l));
                    if has_axis {
                        let set = self.sets_axes(&cls, false);
                        let via = self.target(&mut cls, false, line)?;
                        self.mark_axes(set);
                        self.emit(
                            EventKind::Rapid {
                                from: self.pos,
                                to: via,
                            },
                            line,
                            col,
                        )?;
                        self.pos = via;
                    }
                    let slot = if t == 280 { 28 } else { 30 };
                    self.emit(EventKind::ReferenceMove { slot }, line, col)?;
                    self.pos_lost = Some(line);
                    self.moved = true;
                }
                _ => {}
            }
        }
        // 20. Motion. A G28/G30 block's axis words were its intermediate point (G0/G1 cannot
        // share the block, E-G0G1), so the block has no further motion.
        if self.pos_lost != Some(line) {
            self.motion_step(&mut cls, line, sink)?;
        }
        // 21. Stops.
        if let Some((t, col)) = cls.m[M_STOP] {
            let kind = match t {
                0 => EventKind::Stop(StopKind::Pause),
                10 => EventKind::Stop(StopKind::OptionalPause),
                600 => EventKind::Stop(StopKind::PalletChange),
                20 => EventKind::End(EndKind::M2),
                _ => EventKind::End(EndKind::M30),
            };
            if matches!(kind, EventKind::End(_)) {
                self.ended = true;
            }
            self.emit(kind, line, col)?;
        }
        // Every word must have had an effect (never silently drop, golden rule 2).
        for (i, w) in cls.words.iter().enumerate() {
            if let Some((_, col)) = w
                && cls.used & (1 << i) == 0
            {
                let l = char::from(b'A'.saturating_add(u8::try_from(i).unwrap_or(25)));
                return Err(err(
                    code::E_WORD,
                    *col,
                    format!("{l} word has no effect in this block"),
                ));
            }
        }
        Ok(())
    }

    fn motion_step(
        &mut self,
        cls: &mut Cls,
        line: usize,
        sink: &mut Sink,
    ) -> Result<(), Diagnostic> {
        let err = |c: &'static str, col: usize, msg: String| Diagnostic::new(c, line, col, msg);
        let axis_cols: Vec<usize> = LINEAR
            .iter()
            .chain(&ROTARY)
            .filter(|&&l| cls.has(l))
            .map(|&l| cls.col(l))
            .collect();
        let first_axis_col = axis_cols.iter().copied().min();
        let mut motion_col = None;
        if let Some((t, col)) = cls.g[G_MOTION] {
            motion_col = Some(col);
            self.motion = match t {
                0 => Some(Motion::Rapid),
                10 => Some(Motion::Linear),
                20 => Some(Motion::Arc { ccw: false }),
                30 => Some(Motion::Arc { ccw: true }),
                _ => {
                    if let Some(c) = first_axis_col {
                        return Err(err(
                            code::E_G80AXIS,
                            c,
                            "axis words with G80 (motion cancelled)".to_owned(),
                        ));
                    }
                    self.emit(EventKind::Mode(Mode::MotionCancel), line, col)?;
                    None
                }
            };
        }
        let g53 = cls.g[G_NONMODAL].filter(|g| g.0 == 530).map(|g| g.1);
        let arc_words = b"IJKR".iter().any(|&l| cls.has(l));
        let is_arc = matches!(self.motion, Some(Motion::Arc { .. }));
        if first_axis_col.is_none() && !(is_arc && arc_words) {
            if let Some(col) = g53 {
                return Err(err(code::E_G53, col, "G53 without axis words".to_owned()));
            }
            return Ok(());
        }
        let col = motion_col.or(first_axis_col).unwrap_or(1);
        if !self.profile.modal_motion && motion_col.is_none() {
            return Err(err(
                code::E_UNSUPPORTED,
                col,
                format!(
                    "motion without G0, G1, G2 or G3 in its block: modal motion is not \
                     documented for every motion on {}",
                    self.profile.id
                ),
            ));
        }
        let Some(motion) = self.motion else {
            return Err(err(
                code::E_G80AXIS,
                first_axis_col.unwrap_or(col),
                "axis words without an active motion mode (G0/G1/G2/G3)".to_owned(),
            ));
        };
        if let Some(c) = g53 {
            if self.profile.g53_explicit_motion && motion_col.is_none() {
                return Err(err(
                    code::E_G53,
                    c,
                    format!(
                        "G53 without G0 or G1 in its block: which one it runs as is not \
                         documented ({})",
                        self.profile.id
                    ),
                ));
            }
            if !matches!(motion, Motion::Rapid | Motion::Linear) {
                return Err(err(code::E_G53, c, "G53 needs G0 or G1".to_owned()));
            }
            if self.distance == Distance::Incremental {
                return Err(err(code::E_G53, c, "G53 under G91".to_owned()));
            }
            if self.machine.wcs_origin.is_none() {
                return Err(err(
                    code::E_G53,
                    c,
                    "G53 needs the WCS origin in machine coordinates, which is not known"
                        .to_owned(),
                ));
            }
            if ROTARY.iter().any(|&l| cls.has(l)) {
                return Err(err(
                    code::E_G53,
                    c,
                    "G53 with a rotary axis word".to_owned(),
                ));
            }
        }
        if !self.units_set && !self.warned_nounits {
            self.warned_nounits = true;
            sink.push(err(
                code::W_NOUNITS,
                col,
                format!(
                    "motion before G20/G21: {} assumed ({})",
                    if self.profile.default_units == Units::Mm {
                        "mm"
                    } else {
                        "inch"
                    },
                    self.profile.id
                ),
            ));
        }
        if let Some(at) = self.pos_lost {
            return Err(err(
                code::E_REFPOS,
                col,
                format!(
                    "motion after the G28/G30 on line {at}, which ends at a position the reader cannot know"
                ),
            ));
        }
        let set = self.sets_axes(cls, g53.is_some());
        let to = self.target(cls, g53.is_some(), line)?;
        let from = self.pos;
        let kind = match motion {
            Motion::Rapid => EventKind::Rapid { from, to },
            Motion::Linear => {
                let (f, feed_mode) = self.feed_for(cls, line, col)?;
                EventKind::Linear {
                    from,
                    to,
                    f,
                    feed_mode,
                }
            }
            Motion::Arc { ccw } => self.arc(cls, from, to, ccw, line, col, sink)?,
        };
        self.mark_axes(set);
        self.emit(kind, line, col)?;
        self.pos = to;
        self.moved = true;
        Ok(())
    }

    /// The axes the block's words set to a programmed place, X, Y, Z, A, B, C: a word in
    /// absolute distance mode, or a linear word under G53. Read before [`Interp::target`] takes
    /// the words.
    fn sets_axes(&self, cls: &Cls, g53: bool) -> [bool; 6] {
        let abs = g53 || self.distance == Distance::Absolute;
        let rot = self.distance == Distance::Absolute;
        [
            abs && cls.has(b'X'),
            abs && cls.has(b'Y'),
            abs && cls.has(b'Z'),
            rot && cls.has(b'A'),
            rot && cls.has(b'B'),
            rot && cls.has(b'C'),
        ]
    }

    /// Records the event about to be emitted as the first that sets the axes of `set`.
    fn mark_axes(&mut self, set: [bool; 6]) {
        let next = self.events.len();
        let slots = self.axis_set.iter_mut().chain(self.rotary_set.iter_mut());
        for (slot, s) in slots.zip(set) {
            if s && slot.is_none() {
                *slot = Some(next);
            }
        }
    }

    fn target(&self, cls: &mut Cls, g53: bool, line: usize) -> Result<Joints, Diagnostic> {
        let s = self.units.to_mm();
        let inc = self.distance == Distance::Incremental;
        let mut to = self.pos;
        for (i, &l) in LINEAR.iter().enumerate() {
            if let Some((v, _)) = cls.take(l) {
                let v = v * s;
                let cur = axis(to.xyz, i);
                let new = if g53 {
                    v - self.machine.wcs_origin.map_or(0.0, |o| axis(o, i))
                } else if inc {
                    cur + v
                } else {
                    v
                };
                to.xyz = with_axis(to.xyz, i, new);
            }
        }
        for (i, &l) in ROTARY.iter().enumerate() {
            if let Some((v, _)) = cls.take(l) {
                let cur = rotary(&to, i).unwrap_or(0.0);
                set_rotary(&mut to, i, if inc { cur + v } else { v });
            }
        }
        let big = |x: f64| !x.is_finite() || x.abs() > MAX_POS;
        if big(to.xyz.x)
            || big(to.xyz.y)
            || big(to.xyz.z)
            || [to.a, to.b, to.c].iter().flatten().any(|&x| big(x))
        {
            return Err(Diagnostic::new(
                code::E_VALUE,
                line,
                1,
                "position out of range (|x| > 1e12)",
            ));
        }
        Ok(to)
    }

    /// The feed of a feed move and its mode (gcode.md §5 items 7–8).
    fn feed_for(
        &self,
        cls: &mut Cls,
        line: usize,
        col: usize,
    ) -> Result<(f64, FeedMode), Diagnostic> {
        let err = |c: &'static str, msg: &str| Diagnostic::new(c, line, col, msg);
        match self.feed_mode {
            FeedMode::InverseTime => {
                let (f, _) = cls
                    .take(b'F')
                    .ok_or_else(|| err(code::E_INVTIME_F, "G93 feed move without F"))?;
                if f <= 0.0 {
                    return Err(err(code::E_FEED, "feed move with F = 0"));
                }
                Ok((f, FeedMode::InverseTime))
            }
            fm => match self.feed {
                None => Err(err(code::E_FEED, "feed move before F is set")),
                Some(f) if f <= 0.0 => Err(err(code::E_FEED, "feed move with F = 0")),
                Some(f) => Ok((f * self.units.to_mm(), fm)),
            },
        }
    }

    /// The H of a `G43` the reader accepts (owner decision, issue #12): `G43 H<n>` with n the
    /// tool the last M6 loaded, on a profile that reads it with a tool table. Every other form
    /// is refused, because its offset is controller state the reader cannot know.
    fn g43(&self, cls: &mut Cls, line: usize, col: usize) -> Result<u32, Diagnostic> {
        let refuse = |c: usize, why: String| {
            Diagnostic::new(code::E_UNSUPPORTED, line, c, format!("G43: {why}"))
        };
        let Some((h, hcol)) = cls.take(b'H') else {
            return Err(refuse(
                col,
                "without H the offset is the loaded tool's as the controller is set up; the \
                 reader reads only G43 H<n> with n the tool loaded by the last M6"
                    .to_owned(),
            ));
        };
        let h = int_word(h).ok_or_else(|| {
            Diagnostic::new(
                code::E_VALUE,
                line,
                hcol,
                "H must be a non-negative integer",
            )
        })?;
        match self.loaded {
            None => Err(refuse(
                hcol,
                format!("H{h} before any M6: the tool in the spindle is unknown"),
            )),
            // H0 means "the tool in the spindle" or tool 0 of the table, depending on the
            // changer (LC-G): refused whatever is loaded.
            Some(_) if h == 0 => Err(refuse(
                hcol,
                "H0's meaning depends on the controller's tool changer".to_owned(),
            )),
            Some(t) if t != h => Err(refuse(
                hcol,
                format!(
                    "H{h} is not the loaded tool (T{t}): only the loaded tool's offset is read"
                ),
            )),
            Some(_) => Ok(h),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        cls: &mut Cls,
        from: Joints,
        to: Joints,
        ccw: bool,
        line: usize,
        col: usize,
        sink: &mut Sink,
    ) -> Result<EventKind, Diagnostic> {
        let err = |c: &'static str, col: usize, msg: String| Diagnostic::new(c, line, col, msg);
        if let Some(&l) = ROTARY.iter().find(|&&l| cls.has(l)) {
            return Err(err(
                code::E_ARC_ROTARY,
                cls.col(l),
                "an arc block cannot move a rotary axis".to_owned(),
            ));
        }
        // Plane axes (e1, e2) with e1 × e2 = normal (gcode.md §5 item 6).
        let (e1, e2, n, normal) = match self.plane {
            Plane::Xy => (0, 1, 2, UnitVec3::Z),
            Plane::Zx => (2, 0, 1, UnitVec3::Y),
            Plane::Yz => (1, 2, 0, UnitVec3::X),
        };
        let s = self.units.to_mm();
        let tol = match self.units {
            Units::Mm => self.profile.arc_tol_mm,
            Units::Inch => self.profile.arc_tol_inch * 25.4,
        };
        // A centre word for the axis normal to the plane: an error on RS274NGC, ignored with a
        // warning elsewhere; either way the message names the word and the plane's own words.
        let letter = |i: usize| char::from(OFFSETS.get(i).copied().unwrap_or(b'I'));
        let (gname, in1, in2) = match self.plane {
            Plane::Xy => ("G17", letter(0), letter(1)),
            Plane::Zx => ("G18", letter(0), letter(2)),
            Plane::Yz => ("G19", letter(1), letter(2)),
        };
        let off_n = OFFSETS.get(n).copied().unwrap_or(b'K');
        let offplane = cls.has(off_n).then(|| {
            format!(
                "{} is not a centre word of {gname} (its centre words are {in1} and {in2})",
                off_n as char
            )
        });
        if let Some(why) = &offplane {
            let ocol = cls.col(off_n);
            if self.profile.arc_offplane_error {
                return Err(err(
                    code::E_ARC_OFFPLANE,
                    ocol,
                    format!("{why}; {} refuses it", self.profile.id),
                ));
            }
            sink.push(err(code::W_ARC_OFFPLANE, ocol, format!("{why}; ignored")));
            cls.take(off_n);
        }
        // An arc error after an ignored out-of-plane word names that word as the likely cause.
        let note = |msg: String| match &offplane {
            Some(why) => format!("{msg} ({why})"),
            None => msg,
        };
        let off1 = cls.take(OFFSETS.get(e1).copied().unwrap_or(b'I'));
        let off2 = cls.take(OFFSETS.get(e2).copied().unwrap_or(b'J'));
        let r_word = cls.take(b'R');
        let p_word = cls.take(b'P');
        let mut turns = 0u32;
        if let Some((p, pcol)) = p_word {
            if !self.profile.arc_turns {
                return Err(err(
                    code::E_ARC_P,
                    pcol,
                    format!("P (turns) on an arc is not supported ({})", self.profile.id),
                ));
            }
            if r_word.is_some() {
                return Err(err(
                    code::E_ARC_R,
                    pcol,
                    "P with an R-format arc".to_owned(),
                ));
            }
            turns = int_word(p)
                .filter(|&p| (1..=10_000).contains(&p))
                .map(|p| p - 1)
                .ok_or_else(|| {
                    err(
                        code::E_VALUE,
                        pcol,
                        "P (turns) must be an integer from 1 to 10000".to_owned(),
                    )
                })?;
        }
        let (a1, a2) = (axis(from.xyz, e1), axis(from.xyz, e2));
        let (b1, b2) = (axis(to.xyz, e1), axis(to.xyz, e2));
        let (c1, c2) = if let Some((r, rcol)) = r_word {
            if !self.profile.arc_r {
                return Err(err(
                    code::E_ARC_R,
                    rcol,
                    format!("R-format arcs are not documented for {}", self.profile.id),
                ));
            }
            if off1.is_some() || off2.is_some() {
                return Err(err(
                    code::E_ARC_R,
                    rcol,
                    "R together with centre offsets".to_owned(),
                ));
            }
            if a1 == b1 && a2 == b2 {
                return Err(err(
                    code::E_ARC_R,
                    rcol,
                    "R-format arc with end point = start point".to_owned(),
                ));
            }
            let rr = r.abs() * s;
            let (dx, dy) = (b1 - a1, b2 - a2);
            let d = (dx * dx + dy * dy).sqrt();
            let half = d / 2.0;
            if rr < half - tol {
                return Err(err(
                    code::E_ARC_RADIUS,
                    rcol,
                    format!("radius {rr} mm too small to reach the end point ({d} mm away)"),
                ));
            }
            // Within the tolerance a slightly short radius gives a half circle.
            let h = (rr * rr - half * half).max(0.0).sqrt();
            let sign = if ccw == (r > 0.0) { 1.0 } else { -1.0 };
            let c = (
                a1 + dx / 2.0 - sign * h * dy / d,
                a2 + dy / 2.0 + sign * h * dx / d,
            );
            let sweep = sweep_deg(a1 - c.0, a2 - c.1, b1 - c.0, b2 - c.1, ccw);
            if (165.0..=195.0).contains(&sweep) || sweep > 345.0 {
                sink.push(err(
                    code::W_RARC,
                    rcol,
                    format!("R-format arc of {sweep:.1}°: the centre is ill-conditioned"),
                ));
            }
            c
        } else {
            if off1.is_none() && off2.is_none() {
                return Err(err(
                    code::E_ARC_NOOFFSET,
                    col,
                    note("arc without in-plane centre offsets".to_owned()),
                ));
            }
            let o1 = off1.map_or(0.0, |o| o.0 * s);
            let o2 = off2.map_or(0.0, |o| o.0 * s);
            match self.arc_distance {
                Distance::Incremental => (a1 + o1, a2 + o2),
                Distance::Absolute => {
                    if off1.is_none() || off2.is_none() {
                        return Err(err(
                            code::E_ARC_NOOFFSET,
                            col,
                            note("G90.1 arc needs both in-plane centre coordinates".to_owned()),
                        ));
                    }
                    (o1, o2)
                }
            }
        };
        let r0 = ((a1 - c1) * (a1 - c1) + (a2 - c2) * (a2 - c2)).sqrt();
        let r1 = ((b1 - c1) * (b1 - c1) + (b2 - c2) * (b2 - c2)).sqrt();
        if r0 < 1e-6 {
            return Err(err(
                code::E_ARC_RADIUS,
                col,
                note("arc with zero radius".to_owned()),
            ));
        }
        if (r0 - r1).abs() > tol {
            return Err(err(
                code::E_ARC_RADIUS,
                col,
                note(format!(
                    "start radius {r0} mm and end radius {r1} mm differ by more than {tol} mm"
                )),
            ));
        }
        if self.profile.arc_mode_configurable && !self.arc_mode_set && !self.warned_noarcmode {
            self.warned_noarcmode = true;
            sink.push(err(
                code::W_NOARCMODE,
                col,
                format!(
                    "arc before G90.1/G91.1: the arc distance mode is controller configuration ({})",
                    self.profile.id
                ),
            ));
        }
        let center = with_axis(with_axis(from.xyz, e1, c1), e2, c2);
        let center = with_axis(center, n, axis(from.xyz, n));
        let (f, feed_mode) = self.feed_for(cls, line, col)?;
        Ok(EventKind::Arc {
            from,
            to,
            center,
            normal,
            ccw,
            turns,
            f,
            feed_mode,
        })
    }
}

/// Sweep in degrees, in (0, 360], from start vector (u0, v0) to end vector (u1, v1).
fn sweep_deg(u0: f64, v0: f64, u1: f64, v1: f64, ccw: bool) -> f64 {
    let a = m::atan2(u0 * v1 - v0 * u1, u0 * u1 + v0 * v1); // (-π, π], ccw positive
    let full = 2.0 * m::PI;
    let mut s = if ccw { a } else { -a };
    if s <= 0.0 {
        s += full;
    }
    s * 180.0 / m::PI
}

/// Profile support of a known G code (`Err((code, message))` when rejected).
fn check_g(t: u16, p: &Profile) -> Result<(), (&'static str, String)> {
    let name = show('G', t);
    let unsupported = |why: &str| Err((code::E_UNSUPPORTED, format!("{name}: {why}")));
    if let Some(&(_, why)) = p.g_refused.iter().find(|r| r.0 == t) {
        return unsupported(&format!("{why} ({})", p.id));
    }
    match t {
        410 | 420 | 411 | 421 => Err((
            code::E_COMP,
            format!(
                "{name}: cutter radius compensation is not supported (the controller would offset \
                 the path by a radius only it knows)"
            ),
        )),
        430 if p.g43_loaded_tool && !p.tool_table => unsupported(
            "the machine definition states no tool table, so the offset is controller state the \
             reader cannot know",
        ),
        430 if p.g43_loaded_tool => Ok(()),
        430..=432 => unsupported("tool length offsets are controller state the reader cannot know"),
        100 | 920..=923 => unsupported("coordinate offsets set by the program are not interpreted"),
        382..=385 => unsupported("probing is not supported"),
        730 | 810..=890 => unsupported("canned cycles are not interpreted yet"),
        901 if !p.g90_1 => unsupported(&format!("not supported by {}", p.id)),
        930 if !p.g93 => unsupported(&format!("not supported by {}", p.id)),
        950 if !p.g95 => unsupported(&format!("not supported by {}", p.id)),
        530 if !p.g53 => unsupported(&format!("not supported by {}", p.id)),
        610 if !p.g61 => unsupported(&format!("not supported by {}", p.id)),
        611 if !p.g61_1 => unsupported(&format!("not supported by {}", p.id)),
        640 if !p.g64 => unsupported(&format!("not supported by {}", p.id)),
        980 | 990 if !p.g98_g99 => unsupported(&format!("not supported by {}", p.id)),
        _ => Ok(()),
    }
}

fn check_m(t: u16, p: &Profile) -> Result<(), (&'static str, String)> {
    let name = show('M', t);
    if let Some(&(_, why)) = p.m_refused.iter().find(|r| r.0 == t) {
        return Err((code::E_UNSUPPORTED, format!("{name}: {why} ({})", p.id)));
    }
    let off = match t {
        10 => !p.m1,
        60 => !p.m6,
        70 => !p.m7,
        600 => !p.m60,
        480 | 490 => {
            return Err((
                code::E_UNSUPPORTED,
                format!("{name}: override switches are not interpreted"),
            ));
        }
        _ => false,
    };
    if off {
        Err((
            code::E_UNSUPPORTED,
            format!("{name}: not supported by {}", p.id),
        ))
    } else {
        Ok(())
    }
}
