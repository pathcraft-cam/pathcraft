//! The Verify tab's findings (architecture §9.1): what one calculation of a setup reported, from
//! the oracle's report and the pipeline's diagnostics, grouped by severity, operation and kind,
//! each with what it points at so it can be located.
//!
//! Nothing here judges a program; it reads what the engine returned. Input it cannot read is
//! kept as a finding with its raw text, never dropped (golden rule 2).
//!
//! **Readable verification** (M2b.12, D57). The calculation's [`Verdict`] is said in words and a
//! colour: "passed" only without warnings, "passed with N warnings" in the warning colour while
//! warnings stand (a leftover, `unexpected_leftover`, is one), "failed with N blocking
//! findings". The counts are the report's (`counts`: every finding, listed or not). The findings
//! are grouped by operation and kind ([`VerifyReport::groups`]), each kind with one sentence on
//! what it means for the part ([`part_effect`]). An oracle finding's operation is the one whose
//! lines hold the finding's line (the result's `ops`); findings of no single operation (material
//! left after the whole program, the program's start and end) are the whole program's. Each
//! finding is shown with its numbers at 0.01 ([`Finding::display`]); the message as reported
//! stays in its tooltip. Presentation only: no finding is hidden or dropped, the groups' counts
//! add up to the report's, and the order within a group is the report's (worst first).

use crate::units::Units;
use crate::workspace::location_text;
use pathcraft_engine::Diagnostic;
use pathcraft_engine::Location;
use pathcraft_engine::Severity;
use pathcraft_engine::explain::display_text;
use pathcraft_engine::explain::round_numbers;
use pathcraft_engine::explain::rounded;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// How a finding affects the program, in the order the Verify tab lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// An oracle `block` finding or an error: no program is written.
    Block,
    /// An oracle `warn` finding or a pipeline warning: the program is written, the warning stays.
    Warning,
    /// Metrics and notes.
    Info,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Block, Level::Warning, Level::Info];

    pub fn label(self) -> &'static str {
        match self {
            Level::Block => "blocking",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }

    /// The heading of the group in the Verify tab.
    pub fn heading(self) -> &'static str {
        match self {
            Level::Block => "Blocking (no program is written)",
            Level::Warning => "Warnings",
            Level::Info => "Info",
        }
    }
}

/// `n` and the noun, plural unless `n` is 1: `1 warning`, `42 warnings`.
pub fn count_of(n: u64, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// A duration for display: `42.5 s`, `6 min 49 s`, `1 h 02 min`.
pub fn duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return format!("{seconds} s");
    }
    if seconds < 60.0 {
        return format!("{seconds:.1} s");
    }
    let whole = seconds.round() as u64;
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min {s:02} s")
    }
}

/// The cycle-time estimate of a calculation (`job.run`'s `cycle_time`, beside the oracle's
/// report, M4.10) in words: the total, its split and the tool changes, which are counted, not
/// timed. `None` when the result has none (a warning then says why).
pub fn cycle_time_words(t: &Value) -> Option<String> {
    let total = t["total_s"].as_f64()?;
    let part = |key: &str, noun: &str| {
        t[key]
            .as_f64()
            .filter(|s| *s > 0.0)
            .map(|s| format!("{noun} {}", duration(s)))
    };
    let mut parts: Vec<String> = [
        part("cutting_s", "cutting"),
        part("rapid_s", "rapids"),
        part("dwell_s", "dwells"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let changes = t["tool_changes"].as_u64().unwrap_or(0);
    if changes > 0 {
        parts.push(format!("{} (not timed)", count_of(changes, "tool change")));
    }
    let pauses = t["pauses"].as_u64().unwrap_or(0);
    if pauses > 0 {
        parts.push(format!("{} (not timed)", count_of(pauses, "pause")));
    }
    let mut out = format!("Estimated cycle time {}", duration(total));
    if !parts.is_empty() {
        out.push_str(": ");
        out.push_str(&parts.join(", "));
    }
    Some(out)
}

/// The estimate's time per operation, one line each with the operation's label from `ops`
/// (`id · kind · tool`), then the rest, and the model's assumptions: the tooltip of
/// [`cycle_time_words`].
pub fn cycle_time_details(t: &Value, ops: &[(String, String)]) -> String {
    let mut lines = Vec::new();
    for o in t["ops"].as_array().map_or(&[][..], Vec::as_slice) {
        let id = o["op"].as_str().unwrap_or_default();
        let label = ops
            .iter()
            .find(|(op, _)| op == id)
            .map_or(id, |(_, l)| l.as_str());
        if let Some(s) = o["seconds"].as_f64() {
            lines.push(format!("{label}: {}", duration(s)));
        }
    }
    if let Some(s) = t["other_s"].as_f64() {
        lines.push(format!("Preamble, tool changes and end: {}", duration(s)));
    }
    let m = &t["model"];
    lines.push(format!(
        "An estimate from the machine's axis feeds and accelerations; rapids at most {} \
         mm/min, corners rounded within {} mm unless the program says otherwise.",
        m["rapid_cap_mm_min"], m["corner_tolerance_mm"]
    ));
    lines.join("\n")
}

/// The verdict on one calculation, in words and a colour (D57). The same words stand for the
/// same state in the Verify tab, the job tree, the Program's inspector and the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The oracle passed the program and nothing warns.
    Passed,
    /// The oracle passed the program; this many warnings stand (listed or not, acknowledged or
    /// not). Never shown as a clean pass.
    PassedWithWarnings(u64),
    /// The oracle failed the program with this many blocking findings: nothing is written.
    Failed(u64),
    /// The calculation stopped before the oracle judged a program (the error's code).
    NotVerified(String),
}

impl Verdict {
    /// The verdict on a calculation whose command failed with `outcome`'s code (or succeeded),
    /// with `report` its findings.
    pub fn of(outcome: Result<(), &str>, report: &VerifyReport) -> Verdict {
        let blocking = report.total(Level::Block);
        match outcome {
            Err(code) if code == pathcraft_engine::commands::run::VERIFICATION_FAILED => {
                Verdict::Failed(blocking)
            }
            Err(code) => Verdict::NotVerified(code.to_owned()),
            Ok(()) if blocking > 0 => Verdict::Failed(blocking),
            Ok(()) => match report.total(Level::Warning) {
                0 => Verdict::Passed,
                n => Verdict::PassedWithWarnings(n),
            },
        }
    }

    /// The verdict in words, to follow "setup top": `passed`, `passed with 42 warnings`,
    /// `failed with 20 blocking findings`, `not verified (invalid_job)`.
    pub fn words(&self) -> String {
        match self {
            Verdict::Passed => "passed".to_owned(),
            Verdict::PassedWithWarnings(n) => format!("passed with {}", count_of(*n, "warning")),
            Verdict::Failed(0) => "failed".to_owned(),
            Verdict::Failed(n) => format!("failed with {}", count_of(*n, "blocking finding")),
            Verdict::NotVerified(code) => format!("not verified ({code})"),
        }
    }

    /// Its colour and icon: a clean pass only without warnings.
    pub fn severity(&self) -> crate::theme::Severity {
        use crate::theme::Severity;
        match self {
            Verdict::Passed => Severity::Ok,
            Verdict::PassedWithWarnings(_) => Severity::Warning,
            Verdict::Failed(_) | Verdict::NotVerified(_) => Severity::Error,
        }
    }

    /// Whether the oracle passed the program (with or without warnings).
    pub fn passed(&self) -> bool {
        matches!(self, Verdict::Passed | Verdict::PassedWithWarnings(_))
    }
}

/// What each kind of finding means for the part, in one sentence (the Verify tab's groups): the
/// oracle's codes (oracle.md §2, tested to cover `oracle::report::code`) and the pipeline's
/// warnings met most often. Other codes use their explanation's meaning ([`part_effect`]).
pub const PART_EFFECTS: &[(&str, &str)] = &[
    // The oracle's blocking findings: the program is not written.
    (
        "parse_error",
        "A line of the program cannot be read, so what the machine would do cannot be checked.",
    ),
    (
        "unsupported_construct",
        "The program uses a construct whose effect depends on the controller's settings, so what \
         the machine would do cannot be checked.",
    ),
    (
        "unsupported_axis_mode",
        "The program needs axes or a tool direction this version cannot check yet.",
    ),
    (
        "unsupported",
        "The program uses something this version of the verifier cannot judge yet.",
    ),
    (
        "invalid_input",
        "What the verifier was given cannot be used, so the program cannot be checked.",
    ),
    (
        "preamble",
        "The program does not set units, plane and absolute mode first, so the machine could \
         move in the wrong units or mode.",
    ),
    (
        "feed_missing",
        "A cut would start before any feed rate is set, at a speed nobody chose.",
    ),
    (
        "feed_limit",
        "A move asks for a faster feed than the machine's axes allow, so it would not run as \
         programmed.",
    ),
    (
        "rpm_limit",
        "The spindle speed is outside what the machine's spindle can run.",
    ),
    (
        "unknown_tool",
        "The program calls a tool number the job does not define, so the wrong tool could be in \
         the spindle.",
    ),
    (
        "envelope",
        "A move goes beyond the machine's travel: the machine would stop on a limit or crash.",
    ),
    (
        "rapid_contact",
        "A rapid move would drive the tool into material: a crash that can break the tool and \
         damage the part.",
    ),
    (
        "start_unknown",
        "A move starts before the program has positioned the machine, so on the machine it could \
         run through the work or a clamp.",
    ),
    (
        "beam_on_rapid",
        "The laser would stay on during a rapid move and burn a line where nothing is drawn.",
    ),
    (
        "beam_on_at_end",
        "The laser would still be on when the program ends, burning into the work or the bed.",
    ),
    (
        "power_limit",
        "The laser would be driven outside the power range of the machine or the laser head.",
    ),
    (
        "head_contact",
        "The laser head would run into the part: a crash that can damage the head and the work.",
    ),
    (
        "burn_outside",
        "The laser would burn the work away from the drawing.",
    ),
    (
        "focus_off_surface",
        "The laser would burn out of focus on the part's surface: a wide, faint line, or none.",
    ),
    (
        "unburnt",
        "Parts of the drawing would not be burnt into the work.",
    ),
    (
        "rapid_clearance",
        "A rapid move passes too close above the work, so a small setup error would make it a \
         crash.",
    ),
    (
        "shank_contact",
        "The tool would cut deeper than its flutes, so the shank rubs the material and the tool \
         can break.",
    ),
    (
        "holder_contact",
        "The tool holder would hit the work at spindle speed: tool, holder and part can be \
         damaged.",
    ),
    (
        "fixture_contact",
        "The tool would hit a clamp or fixture: tool, fixture and part can be damaged.",
    ),
    (
        "spindle_off_cut",
        "The tool would cut while the spindle stands still and would break.",
    ),
    (
        "ramp_angle",
        "The tool would go down into material more steeply than it can cut, and can break.",
    ),
    (
        "drill_off_axis",
        "A drill would move sideways in material, which can bend or break it.",
    ),
    (
        "gouge",
        "The cutter would cut into the finished part: the part would be damaged there.",
    ),
    (
        "arc_tolerance",
        "The controller cuts arcs as short straight lines that may stray further than the gouge \
         limit, so set its arc tolerance to 0.01 mm or less.",
    ),
    (
        "part_not_closed",
        "The part's mesh has holes, so cuts into the part cannot be found.",
    ),
    // The oracle's warnings: the program is written.
    (
        "part_not_held",
        "The part would come loose during cutting and can be thrown at the tool.",
    ),
    (
        "engagement_over_target",
        "The tool cuts with more of its edge in the material than the operation planned, which \
         loads the tool more than its feed was chosen for.",
    ),
    (
        "unexpected_leftover",
        "Material stays above the finished shape: the part is not to size there until another \
         pass or the operator removes it.",
    ),
    (
        "envelope_span_only",
        "Only the program's size was checked against the machine's travel, not where it lies.",
    ),
    (
        "grid_coarsened",
        "The stock was checked on a coarser grid, so very small defects can be missed.",
    ),
    (
        "gcode_warning",
        "The program can be read, but a line in it deserves a look.",
    ),
    // The oracle's metrics.
    (
        "ignored_leftover",
        "Material stays where the job means to leave it (a holding tab): remove it after \
         machining.",
    ),
    (
        "scrap",
        "The material is cut away from the part and stays in the frame or falls out, so nothing \
         of it is left on the part.",
    ),
    // The pipeline's warnings met most often.
    (
        "unreachable",
        "The tool is too large for part of the shape (an inside corner, a narrow slot), so \
         material stays there.",
    ),
];

/// One sentence on what findings of `code` mean for the part: [`PART_EFFECTS`], otherwise the
/// code's explanation.
pub fn part_effect(code: &str) -> Option<&'static str> {
    PART_EFFECTS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, s)| *s)
        .or_else(|| crate::messages::explanation(code).map(|x| x.meaning))
}

/// The heading of a kind of finding: its explanation's title, or the code.
pub fn kind_title(code: &str) -> String {
    crate::messages::explanation(code).map_or_else(|| code.to_owned(), |x| x.title.to_owned())
}

/// A place in a posted program: the file's index in the setup's files (the oracle's `file`),
/// 1-based line and byte column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcodeRef {
    pub file: usize,
    pub line: usize,
    pub column: usize,
}

/// One finding of a calculation.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub level: Level,
    pub code: String,
    pub message: String,
    /// From the oracle's report; otherwise a diagnostic of the pipeline (generation, posting).
    pub oracle: bool,
    /// The operation it concerns.
    pub op: Option<String>,
    /// A point in the setup's workpiece frame (its WCS), mm.
    pub point: Option<[f64; 3]>,
    pub gcode: Option<GcodeRef>,
    /// The name of the file its G-code line is in, as the report names it (`files[].name`,
    /// the engine's one rule: `T1`, or `3.T1` when a tool comes back); `None` when the report
    /// does not name it, and the file is said by its place.
    pub file: Option<String>,
    /// Where it points, as text (a pointer into the job, a file and line, …), as reported.
    pub place: Option<String>,
}

impl Finding {
    /// Whether click-to-locate has anything to show.
    pub fn locatable(&self) -> bool {
        self.op.is_some() || self.point.is_some() || self.gcode.is_some()
    }

    /// The finding as reported, on one line: severity, code, message and place, unrounded (the
    /// row's tooltip).
    pub fn text(&self) -> String {
        let mut s = format!("{}: {}: {}", self.level.label(), self.code, self.message);
        if let Some(p) = &self.place {
            s.push_str(&format!(" (at {p})"));
        }
        s
    }

    /// The finding for people to read: its message with numbers at 0.01, and where it is (a
    /// point as X, Y and Z, a line of a file). A diagnostic of the operation its group names
    /// says no more than its message; another keeps its place, its numbers rounded.
    pub fn display(&self) -> String {
        self.display_in(Units::Mm)
    }

    /// [`Finding::display`] with its point in `u` (M2c.5): in inches with four decimals and
    /// its unit, as the shell shows lengths; the message is the verifier's, in mm, and says so
    /// itself.
    pub fn display_in(&self, u: Units) -> String {
        let message = display_text(&self.message);
        let message = message.strip_suffix('.').unwrap_or(&message);
        let mut at = Vec::new();
        if let Some(p) = self.point {
            at.push(match u {
                Units::Mm => format!(
                    "X {} Y {} Z {}",
                    rounded(p[0]),
                    rounded(p[1]),
                    rounded(p[2])
                ),
                Units::Inch => format!(
                    "X {} Y {} Z {} {}",
                    u.num(p[0]),
                    u.num(p[1]),
                    u.num(p[2]),
                    u.length()
                ),
            });
        }
        if let Some(g) = self.gcode {
            at.push(format!(
                "line {} of {}",
                g.line,
                file_words(self.file.as_deref(), g)
            ));
        }
        if at.is_empty()
            && self.op.is_none()
            && let Some(p) = &self.place
        {
            at.push(round_numbers(p));
        }
        if at.is_empty() {
            format!("{message}.")
        } else {
            format!("{message}, at {}.", at.join(", "))
        }
    }
}

/// A kind of finding with more findings than the report lists (it keeps the worst of each).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unlisted {
    pub code: String,
    /// Its listed findings' level; blocking when none is listed.
    pub level: Level,
    /// How many there are in all (the report's `counts`).
    pub total: u64,
    /// How many of them the report lists.
    pub listed: u64,
}

impl Unlisted {
    /// How many the report counts without listing them.
    pub fn more(&self) -> u64 {
        self.total.saturating_sub(self.listed)
    }
}

/// Findings of one kind in one operation (or the whole program), as the Verify tab groups them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub level: Level,
    /// The operation; `None` for the whole program (no single operation).
    pub op: Option<String>,
    pub code: String,
    /// Indices into [`VerifyReport::findings`], in the report's order (worst first).
    pub listed: Vec<usize>,
    /// Findings of this kind the report counts but does not list (in the whole program's group:
    /// they may be any operation's).
    pub unlisted: u64,
}

impl Group {
    /// How many findings the group stands for, listed or not.
    pub fn count(&self) -> u64 {
        (self.listed.len() as u64).saturating_add(self.unlisted)
    }
}

/// Everything the Verify tab shows of one calculation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VerifyReport {
    /// Grouped by level (blocking first), in report order within a level.
    pub findings: Vec<Finding>,
    /// The oracle's verdict; `None` when the oracle did not run (the pipeline failed before it).
    pub pass: Option<bool>,
    pub coverage_pct: Option<f64>,
    /// Kinds with more findings than the report lists.
    pub unlisted: Vec<Unlisted>,
    /// The calculated job's operations in run order: id and label (`id · kind · tool`).
    pub ops: Vec<(String, String)>,
    /// The lines each operation wrote (the result's `ops`), in program order: the playback's
    /// timeline splits the steps by them (M2b.22).
    pub runs: Vec<OpRun>,
    /// Indices into `findings` of acknowledged warnings. Acknowledged warnings stay listed.
    pub acknowledged: BTreeSet<usize>,
    /// The largest radial engagement of each operation, in the report's order, then that of
    /// the cutting moves outside every operation (the report's `engagement`).
    pub engagement: Vec<Engagement>,
}

/// One operation's largest radial engagement as the oracle measured it (the report's
/// `engagement`, oracle.md §2 step 3c): how much of the front half of the tool's edge stands in
/// material, 180° in a slot.
#[derive(Debug, Clone, PartialEq)]
pub struct Engagement {
    /// The operation's id; `None` for the cutting moves on lines of no operation (files that
    /// are not the job's own program).
    pub op: Option<String>,
    /// The largest engagement of the level and rising moves (degrees), where it is and the
    /// name of its file (as for [`Finding::file`]); `None` when the operation cuts no such move.
    pub max: Option<(f64, GcodeRef, Option<String>)>,
    /// The largest engagement of the descending moves (ramps, helices), reported apart.
    pub descending: Option<f64>,
    /// The operation's declared target (degrees), if it has one.
    pub target: Option<f64>,
}

/// Degrees for display: one decimal, none for a whole number (`180°`, `66.8°`).
pub fn degrees(x: f64) -> String {
    let tenths = (x * 10.0).round();
    if tenths % 10.0 == 0.0 {
        format!("{:.0}°", tenths / 10.0)
    } else {
        format!("{:.1}°", tenths / 10.0)
    }
}

impl VerifyReport {
    /// Listed findings of `level`.
    pub fn count(&self, level: Level) -> usize {
        self.findings.iter().filter(|f| f.level == level).count()
    }

    /// Findings of `level`, listed or not: the report's counts.
    pub fn total(&self, level: Level) -> u64 {
        self.unlisted
            .iter()
            .filter(|u| u.level == level)
            .fold(self.count(level) as u64, |n, u| n.saturating_add(u.more()))
    }

    /// Acknowledges warning `index`; anything else is left as it is.
    pub fn acknowledge(&mut self, index: usize) -> bool {
        match self.findings.get(index) {
            Some(f) if f.level == Level::Warning => self.acknowledged.insert(index),
            _ => false,
        }
    }

    /// Warnings not acknowledged yet.
    pub fn open_warnings(&self) -> usize {
        self.findings
            .iter()
            .enumerate()
            .filter(|(i, f)| f.level == Level::Warning && !self.acknowledged.contains(i))
            .count()
    }

    /// The operations a listed blocking finding is in (its line in their lines, or an error
    /// pointing at them): where the job tree shows a failure (M2b.18). Findings of no single
    /// operation, and those only counted, name none.
    pub fn blocking_ops(&self) -> BTreeSet<&str> {
        self.findings
            .iter()
            .filter(|f| f.level == Level::Block)
            .filter_map(|f| f.op.as_deref())
            .collect()
    }

    /// How operation `op` is named: its label, or its id when the job no longer has it.
    pub fn op_label(&self, op: &str) -> String {
        self.ops
            .iter()
            .find(|(id, _)| id == op)
            .map_or_else(|| op.to_owned(), |(_, label)| label.clone())
    }

    /// One line of the Verify tab on an operation's engagement ([`Engagement`]): "pocket-1 ·
    /// pocket · flat6: largest engagement 180° at line 33 of file T1; ramps and helices 180°".
    pub fn engagement_words(&self, e: &Engagement) -> String {
        let who = match &e.op {
            Some(op) => self.op_label(op),
            None => "Moves of no operation".to_owned(),
        };
        let mut out = match &e.max {
            Some((deg, g, file)) => format!(
                "{who}: largest engagement {} at line {} of {}",
                degrees(*deg),
                g.line,
                file_words(file.as_deref(), *g)
            ),
            None => format!("{who}: no level cut"),
        };
        if let Some(d) = e.descending {
            out.push_str(&format!("; ramps and helices {}", degrees(d)));
        }
        if let Some(t) = e.target {
            out.push_str(&format!("; target {}", degrees(t)));
        }
        out
    }

    /// The heading of group `g`: the kind's title, where (its operation; the whole program; or,
    /// for findings only counted, "not listed", since the report names no line for them), and
    /// how many findings it stands for.
    pub fn group_heading(&self, g: &Group) -> String {
        let place = match &g.op {
            Some(op) => self.op_label(op),
            None if g.listed.is_empty() => "not listed".to_owned(),
            None => "whole program".to_owned(),
        };
        format!("{} · {place} ({})", kind_title(&g.code), g.count())
    }

    /// The findings grouped by level, then operation (in run order; the whole program's last),
    /// then kind (in the order the report lists them), each group in the report's order. Every
    /// finding is in exactly one group, and a kind's unlisted findings are in its whole-program
    /// group, so the groups' counts add up to the report's.
    pub fn groups(&self) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::new();
        for (i, f) in self.findings.iter().enumerate() {
            let k = group_index(&mut out, f.level, f.op.as_ref(), &f.code);
            if let Some(g) = out.get_mut(k) {
                g.listed.push(i);
            }
        }
        for u in self.unlisted.iter().filter(|u| u.more() > 0) {
            let k = group_index(&mut out, u.level, None, &u.code);
            if let Some(g) = out.get_mut(k) {
                g.unlisted = g.unlisted.saturating_add(u.more());
            }
        }
        // Operations in run order, then those the job no longer has, then the whole program;
        // kinds in the order the findings list them. The sort is stable.
        let first_of = |code: &str| {
            self.findings
                .iter()
                .position(|f| f.code == code)
                .unwrap_or(usize::MAX)
        };
        let op_rank = |op: &Option<String>| match op {
            Some(op) => (
                0,
                self.ops
                    .iter()
                    .position(|(id, _)| id == op)
                    .unwrap_or(usize::MAX),
            ),
            None => (1, 0),
        };
        out.sort_by_key(|g| (g.level, op_rank(&g.op), first_of(&g.code)));
        out
    }
}

/// The index of the group of `level`, `op` and `code` in `groups`, added at the end when there
/// is none.
fn group_index(groups: &mut Vec<Group>, level: Level, op: Option<&String>, code: &str) -> usize {
    if let Some(k) = groups
        .iter()
        .position(|g| g.level == level && g.op.as_ref() == op && g.code == code)
    {
        return k;
    }
    groups.push(Group {
        level,
        op: op.cloned(),
        code: code.to_owned(),
        listed: Vec::new(),
        unlisted: 0,
    });
    groups.len() - 1
}

fn level_of(severity: Severity) -> Level {
    match severity {
        Severity::Error => Level::Block,
        Severity::Warning => Level::Warning,
        Severity::Info => Level::Info,
    }
}

fn index(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

/// Three finite numbers.
fn point(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    let p = [a.first()?, a.get(1)?, a.get(2)?].map(|x| x.as_f64());
    match p {
        [Some(x), Some(y), Some(z)] if a.len() == 3 && [x, y, z].iter().all(|c| c.is_finite()) => {
            Some([x, y, z])
        }
        _ => None,
    }
}

/// The operation a JSON pointer into the job names (`/setups/<i>/operations/<j>…`).
fn op_at(job: &Value, pointer: &str) -> Option<String> {
    let mut parts = pointer.strip_prefix('/')?.split('/');
    let (s, i, o, j) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if s != "setups" || o != "operations" {
        return None;
    }
    let (i, j) = (i.parse::<usize>().ok()?, j.parse::<usize>().ok()?);
    job["setups"]
        .get(i)?
        .get("operations")?
        .get(j)?
        .get("id")?
        .as_str()
        .map(str::to_owned)
}

/// A run of lines one operation wrote (`job.run`'s and `sim.render_png`'s `ops`): its
/// file (an index into the result's files) and its first and last line, 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRun {
    pub op: String,
    pub file: usize,
    pub first: usize,
    pub last: usize,
}

/// The runs of `ops`; an entry that does not read as one names no operation (its findings
/// stay, as the whole program's).
fn op_runs(ops: Option<&Value>) -> Vec<OpRun> {
    ops.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    Some(OpRun {
                        op: r["op"].as_str()?.to_owned(),
                        file: index(&r["file"])?,
                        first: index(&r["first"])?,
                        last: index(&r["last"])?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The entries of a report's `engagement` section (oracle.md §2 step 3c): its operations in
/// order, then `outside_operations`; `names` are the report's file names. An entry that does
/// not read as one is left out (its numbers stay in the report; it judges nothing).
fn engagement(section: &Value, names: &[String]) -> Vec<Engagement> {
    let deg = |v: &Value| v["deg"].as_f64().filter(|d| d.is_finite());
    let one = |o: &Value, op: Option<String>| -> Engagement {
        let max = deg(&o["max"]).and_then(|d| {
            let g = GcodeRef {
                file: index(&o["max"]["file"])?,
                line: index(&o["max"]["line"])?,
                column: index(&o["max"]["column"]).unwrap_or(0),
            };
            let name = names.get(g.file).filter(|n| !n.is_empty()).cloned();
            Some((d, g, name))
        });
        Engagement {
            op,
            max,
            descending: deg(&o["descending_max"]),
            target: o["target_deg"].as_f64(),
        }
    };
    let mut out: Vec<Engagement> = section["operations"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|o| Some(one(o, Some(o["name"].as_str()?.to_owned()))))
        .collect();
    if section["outside_operations"].is_object() {
        out.push(one(&section["outside_operations"], None));
    }
    out
}

/// The calculated job's operations in run order, with their labels as the operation list shows
/// them (`id · kind · tool`).
fn op_labels(job: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for setup in job["setups"].as_array().map_or(&[][..], Vec::as_slice) {
        for op in setup["operations"]
            .as_array()
            .map_or(&[][..], Vec::as_slice)
        {
            let Some(id) = op["id"].as_str() else {
                continue;
            };
            let kind = crate::editors::op_kind(op);
            let label = match op["tool"].as_str() {
                Some(tool) => format!("{id} · {kind} · {tool}"),
                None => format!("{id} · {kind}"),
            };
            out.push((id.to_owned(), label));
        }
    }
    out
}

/// "file 3.T1" for a file the report names, else "file 3" (its place, 1-based).
fn file_words(name: Option<&str>, g: GcodeRef) -> String {
    match name {
        Some(n) => format!("file {n}"),
        None => format!("file {}", g.file.saturating_add(1)),
    }
}

/// A finding of the oracle's report (oracle.md §2: `code`, `severity`, `file`, `line`,
/// `column`, `at`, `message`, …); its operation is the one whose lines hold its line. `names`
/// are the report's file names (`files[].name`), in the files' order.
fn oracle_finding(f: &Value, runs: &[OpRun], names: &[String]) -> Finding {
    let code = f["code"].as_str().unwrap_or("unknown").to_owned();
    // An unknown severity is treated as blocking, never as less than it may be.
    let level = match f["severity"].as_str() {
        Some("warn") => Level::Warning,
        Some("metric") => Level::Info,
        _ => Level::Block,
    };
    let mut message = f["message"].as_str().unwrap_or_default().to_owned();
    if message.is_empty() {
        message = f.to_string();
    }
    let file = index(&f["file"]).unwrap_or(0);
    let gcode = index(&f["line"]).filter(|&l| l > 0).map(|line| GcodeRef {
        file,
        line,
        column: index(&f["column"]).unwrap_or(0),
    });
    let point = point(&f["at"]);
    let name = gcode
        .and_then(|g| names.get(g.file))
        .filter(|n| !n.is_empty())
        .cloned();
    let place = match (&gcode, &point) {
        (Some(g), Some(p)) => Some(format!(
            "{} line {}, ({}, {}, {})",
            file_words(name.as_deref(), *g),
            g.line,
            p[0],
            p[1],
            p[2]
        )),
        (Some(g), None) => Some(format!(
            "{} line {}",
            file_words(name.as_deref(), *g),
            g.line
        )),
        (None, Some(p)) => Some(format!("({}, {}, {})", p[0], p[1], p[2])),
        (None, None) => None,
    };
    let op = gcode.and_then(|g| {
        runs.iter()
            .find(|r| r.file == g.file && r.first <= g.line && g.line <= r.last)
            .map(|r| r.op.clone())
    });
    Finding {
        level,
        code,
        message,
        oracle: true,
        op,
        point,
        gcode,
        file: name,
        place,
    }
}

/// A diagnostic of the pipeline; `job` is the job as calculated, for operation pointers.
fn diagnostic_finding(d: &Value, job: &Value) -> Finding {
    let Ok(d) = serde_json::from_value::<Diagnostic>(d.clone()) else {
        // Kept, with its raw text: nothing the engine reports is dropped.
        return Finding {
            level: Level::Warning,
            code: crate::messages::code::UNREADABLE_DIAGNOSTIC.to_owned(),
            message: d.to_string(),
            oracle: false,
            op: None,
            point: None,
            gcode: None,
            file: None,
            place: None,
        };
    };
    let mut f = Finding {
        level: level_of(d.severity),
        code: d.code,
        message: d.message,
        oracle: false,
        op: None,
        point: None,
        gcode: None,
        file: None,
        place: d.location.as_ref().map(location_text),
    };
    match d.location {
        Some(Location::Op { op_id }) => f.op = Some(op_id),
        // An operation's diagnostic with a place (M2l.12): its operation, and the point
        // *Locate* goes to.
        Some(Location::Job { pointer, at }) => {
            f.op = op_at(job, &pointer);
            f.point = at.filter(|p| p.iter().all(|c| c.is_finite()));
        }
        Some(Location::File {
            pointer: Some(pointer),
            ..
        }) => f.op = op_at(job, &pointer),
        Some(Location::Point { at }) if at.iter().all(|c| c.is_finite()) => f.point = Some(at),
        Some(Location::GcodeLine { line }) => {
            f.gcode = usize::try_from(line).ok().map(|line| GcodeRef {
                file: 0,
                line,
                column: 0,
            })
        }
        _ => {}
    }
    f
}

/// The findings of one calculation: the oracle's `report` (when the oracle ran) with the lines
/// each operation wrote (`ops`, the result's), the pipeline's `diagnostics`, and the command's
/// error (`code`, `message`, `location`) when it failed for another reason than the oracle's
/// verdict. The report's findings also come back as diagnostics; each is listed once, from the
/// report, which has its point.
pub fn build(
    job: &Value,
    report: Option<&Value>,
    ops: Option<&Value>,
    diagnostics: &[Value],
    error: Option<&Value>,
) -> VerifyReport {
    let mut out = VerifyReport {
        ops: op_labels(job),
        ..VerifyReport::default()
    };
    let runs = op_runs(ops);
    out.runs = runs.clone();
    let mut from_report = BTreeSet::new();
    if let Some(r) = report.filter(|r| r.is_object()) {
        out.pass = r["pass"].as_bool();
        out.coverage_pct = r["metrics"]["coverage_pct"].as_f64();
        let listed = r["findings"].as_array().map_or(&[][..], Vec::as_slice);
        // The files' names, as `job.run` names them (an unnamed file: empty, said by place).
        let names: Vec<String> = r["files"]
            .as_array()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|f| f["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        out.engagement = engagement(&r["engagement"], &names);
        // Per code: how many are listed, and their level.
        let mut per_code: BTreeMap<String, (u64, Level)> = BTreeMap::new();
        for f in listed {
            let f = oracle_finding(f, &runs, &names);
            from_report.insert((f.code.clone(), f.message.clone()));
            let n = per_code.entry(f.code.clone()).or_insert((0, f.level));
            n.0 = n.0.saturating_add(1);
            out.findings.push(f);
        }
        if let Some(counts) = r["counts"].as_object() {
            for (code, n) in counts {
                let total = n.as_u64().unwrap_or(0);
                // A kind none of whose findings is listed counts as blocking, never as less
                // than it may be.
                let (listed, level) = per_code.get(code).copied().unwrap_or((0, Level::Block));
                if total > listed {
                    out.unlisted.push(Unlisted {
                        code: code.clone(),
                        level,
                        total,
                        listed,
                    });
                }
            }
        }
    }
    if let Some(e) = error {
        out.findings.push(diagnostic_finding(
            &serde_json::json!({
                "severity": "error",
                "code": e["code"],
                "message": e["message"],
                "location": e["location"],
            }),
            job,
        ));
    }
    for d in diagnostics {
        let key = (
            d["code"].as_str().unwrap_or_default().to_owned(),
            d["message"].as_str().unwrap_or_default().to_owned(),
        );
        if from_report.contains(&key) {
            continue;
        }
        out.findings.push(diagnostic_finding(d, job));
    }
    // Blocking first; a stable sort keeps the report's order (worst first) within a level.
    out.findings.sort_by_key(|f| f.level);
    out
}

#[cfg(test)]
#[path = "findings_tests.rs"]
mod tests;
