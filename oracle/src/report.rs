//! The verification report (docs/oracle.md §2, step 5): deterministic JSON with findings of
//! three severities, counts, the worst instances of every check, and metrics.

use serde::Serialize;
use std::collections::BTreeMap;

/// Finding codes.
pub mod code {
    /// A parse error (`detail` holds the gcode.md §6 code).
    pub const PARSE_ERROR: &str = "parse_error";
    /// A parser warning whose meaning depends on controller configuration (oracle.md §2 step 1).
    pub const UNSUPPORTED_CONSTRUCT: &str = "unsupported_construct";
    /// Any other parser warning (`detail` holds the code).
    pub const GCODE_WARNING: &str = "gcode_warning";
    /// An axis the machine lacks, a tool axis other than +Z, rotary motion, rotary stock or a
    /// cylindrical clearance surface (architecture §12).
    pub const UNSUPPORTED_AXIS_MODE: &str = "unsupported_axis_mode";
    /// A construct or input this build of the oracle cannot judge yet (other cutters: M3/M5,
    /// keep-down rapids, an arc of too many chords, ...).
    pub const UNSUPPORTED: &str = "unsupported";
    /// Malformed oracle input (NaN limits, bad tool data, a grid too large even when coarsened).
    pub const INVALID_INPUT: &str = "invalid_input";
    pub const PREAMBLE: &str = "preamble";
    pub const FEED_MISSING: &str = "feed_missing";
    pub const FEED_LIMIT: &str = "feed_limit";
    pub const RPM_LIMIT: &str = "rpm_limit";
    pub const UNKNOWN_TOOL: &str = "unknown_tool";
    pub const ENVELOPE: &str = "envelope";
    pub const ENVELOPE_SPAN_ONLY: &str = "envelope_span_only";
    /// A move that starts where the program has not set every linear axis, other than the
    /// retract to the clearance plane and the XY move on it (oracle.md §2 step 2).
    pub const START_UNKNOWN: &str = "start_unknown";
    pub const RAPID_CONTACT: &str = "rapid_contact";
    pub const RAPID_CLEARANCE: &str = "rapid_clearance";
    pub const SHANK_CONTACT: &str = "shank_contact";
    /// A holder section, or the stack continued above it, touches stock or the part (M6.9;
    /// `detail` names the piece).
    pub const HOLDER_CONTACT: &str = "holder_contact";
    /// The tool (cutter, shank or the column above it) touches a fixture.
    pub const FIXTURE_CONTACT: &str = "fixture_contact";
    pub const SPINDLE_OFF_CUT: &str = "spindle_off_cut";
    pub const RAMP_ANGLE: &str = "ramp_angle";
    /// A drill removes material on a move that is not along its axis: its part across the
    /// axis exceeds `height_noise_mm`, or the axis turns (D151, oracle.md §2 step 3).
    pub const DRILL_OFF_AXIS: &str = "drill_off_axis";
    pub const GOUGE: &str = "gouge";
    /// The controller cuts arcs as line segments within a tolerance above the gouge tolerance
    /// (`controller.arc_tolerance_mm`, D94): a cut arc could lie inside the part by more than
    /// the verifier allows, and the text does not show it.
    pub const ARC_TOLERANCE: &str = "arc_tolerance";
    pub const PART_NOT_CLOSED: &str = "part_not_closed";
    /// A part beside a declared profile tab whose material at the tab's top does not reach the
    /// stock's edge in the final stock: the program cuts it free (oracle.md §2 step 4b, #335).
    pub const PART_NOT_HELD: &str = "part_not_held";
    pub const UNEXPECTED_LEFTOVER: &str = "unexpected_leftover";
    pub const GRID_COARSENED: &str = "grid_coarsened";
    /// An operation's largest measured radial engagement is above its declared target by more
    /// than the allowed excess (oracle.md §2 step 3c).
    pub const ENGAGEMENT_OVER_TARGET: &str = "engagement_over_target";
    /// Leftover inside a declared ignore region (reported, never hidden).
    pub const IGNORED_LEFTOVER: &str = "ignored_leftover";
    /// Stock a through-cut separates from the part, which the part no longer holds (a plate's
    /// frame, a hole's slug): reported with its area, left out of coverage (oracle.md §2
    /// step 4c, D162).
    pub const SCRAP: &str = "scrap";
    /// Laser (oracle.md §2b): a rapid while the beam is on (M3/M4 with S above 0).
    pub const BEAM_ON_RAPID: &str = "beam_on_rapid";
    /// Laser: the beam still on at the program's end (M2/M30, or the end of the file).
    pub const BEAM_ON_AT_END: &str = "beam_on_at_end";
    /// Laser: a commanded power outside the machine's or the laser head's range.
    pub const POWER_LIMIT: &str = "power_limit";
    /// Laser: the head (the column from `focus_distance` above the focus up) reaches into the
    /// part.
    pub const HEAD_CONTACT: &str = "head_contact";
    /// Laser: the beam burns farther from the drawing than the track tolerance.
    pub const BURN_OUTSIDE: &str = "burn_outside";
    /// Laser (D159): the focus of a line projected onto a part lies farther from that part's
    /// surface than the job's `focus_tolerance`, or over no surface of it.
    pub const FOCUS_OFF_SURFACE: &str = "focus_off_surface";
    /// Laser: drawn lines or filled regions the beam never burns (quality).
    pub const UNBURNT: &str = "unburnt";
    /// The caller's cancellation token stopped the run (`geom::cancel::CANCELLED`): the error of
    /// a cancelled snapshot or playback call. A cancelled verification returns no report.
    pub const CANCELLED: &str = pathcraft_geom::cancel::CANCELLED;
}

/// How a finding affects the program (oracle.md §2, step 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Safety: the program fails and no file is written.
    Block,
    /// Quality: the file is written, the warning stays visible.
    Warn,
    /// A number the corpus compares with its floors.
    Metric,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    /// Index of the file in the sequence (0 for a single program).
    pub file: usize,
    /// 1-based source line and byte column; 0 when the finding concerns no single line.
    pub line: usize,
    pub column: usize,
    /// A point in the WCS (mm), where the finding has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// The measured quantity (depth, feed, angle, area, ...), where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// The limit it was compared with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    /// Extra classification: the gcode.md §6 code, or which gouge finder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub message: String,
}

impl Finding {
    pub(crate) fn new(code: &'static str, severity: Severity, message: impl Into<String>) -> Self {
        Finding {
            code,
            severity,
            file: 0,
            line: 0,
            column: 0,
            at: None,
            value: None,
            limit: None,
            detail: None,
            message: message.into(),
        }
    }

    pub(crate) fn at_line(mut self, file: usize, line: usize, column: usize) -> Self {
        self.file = file;
        self.line = line;
        self.column = column;
        self
    }

    pub(crate) fn point(mut self, x: f64, y: f64, z: f64) -> Self {
        if x.is_finite() && y.is_finite() && z.is_finite() {
            self.at = Some([x, y, z]);
        }
        self
    }

    pub(crate) fn value(mut self, v: f64) -> Self {
        self.value = v.is_finite().then_some(v);
        self
    }

    pub(crate) fn limit(mut self, v: f64) -> Self {
        self.limit = v.is_finite().then_some(v);
        self
    }

    pub(crate) fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }
}

/// Results of one file of a sequence.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileReport {
    pub name: String,
    pub pass: bool,
    /// Findings of this file by code (all severities).
    pub counts: BTreeMap<&'static str, u64>,
    pub removed_volume_mm3: f64,
    pub moves: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Metrics {
    /// Share of the initial stock cells whose final height is within tolerance of the target
    /// (no gouge, no unexpected leftover), in %. On the tri-dexel rays of a rotary setup
    /// (M6.8): the share of the stretches of the start outside the part that are covered.
    pub coverage_pct: f64,
    /// A rotary setup's coverage per face of its part (M6.8; `Expectations::faces`); omitted
    /// when the part has no faces or the setup is judged on the heightmap.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub coverage_by_face: Vec<FaceCoverage>,
    /// Judged on the tri-dexel rays (a rotary setup, M6.8, D68) rather than the heightmap;
    /// omitted when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tri_dexel: bool,
    pub removed_volume_mm3: f64,
    /// Deepest gouge of either finder (mm), 0 when none.
    pub max_gouge_mm: f64,
    /// Largest height above the leftover threshold's target (mm), 0 when none.
    pub max_leftover_mm: f64,
    /// Heightmap cell actually used (mm), after any coarsening.
    pub cell_mm: f64,
    pub cell_coarsened: bool,
    pub grid_cells: u64,
    /// Sampling error of the sweep: the arc chord tolerance when the program has arcs (every
    /// point of an arc lies within it of its chord; the exact part and fixture checks grow the
    /// cutter by it), else 0, because the flat-cutter sweep of a line is exact at cell centres.
    pub sweep_error_mm: f64,
    /// Pose deviation bound of the joint-space subdivision (0: no rotary joint moves in M0).
    pub fk_subdivision_mm: f64,
    pub tol_gouge_mm: f64,
    pub tol_leftover_mm: f64,
    /// The importer's tessellation tolerance, when known: a pass means "within `tol_gouge` of
    /// the mesh", not of the CAD model, when the mesh is coarser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tessellation_tol_mm: Option<f64>,
    /// Area of leftover inside declared ignore regions (mm²).
    pub ignored_leftover_area_mm2: f64,
    /// Leftover on the faces the job does not ask the program to finish (M2h.13,
    /// [`crate::VerifyInput`]'s `expect.target_triangles`): its area (mm²), left out of the
    /// coverage share; omitted when 0.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub unselected_leftover_area_mm2: f64,
    /// Its highest stock above the target, normal to the part's surface (mm); omitted when 0.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub unselected_leftover_max_mm: f64,
    /// Stock a through-cut separates from the part (D162, `scrap`): its area above the
    /// leftover allowance (mm²), left out of the coverage share; omitted when 0.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub scrap_area_mm2: f64,
    /// Whether leftover was judged against the achievable surface of the program's tools
    /// (false when the program loads no tool: then against part + allowance alone).
    pub achievable_surface: bool,
    /// Cells judged against the target alone because the achievable surface of a ball or
    /// bull-nose cutter ran past its work cap there (never excuses leftover); omitted when 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub achievable_skipped_cells: u64,
    /// Measured scallop (mm): the highest final stock above its target (part + allowance, or
    /// the achievable surface) among the cells counted as covered, i.e. within `scallop_max +
    /// tol.leftover` of it, both measured normal to the part's surface (D54: the height above
    /// the target times cos θ of the facet under the cell). Reported when the program uses a
    /// ball or bull-nose cutter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scallop_mm: Option<f64>,
    /// Cell size of the tiles over the engraving region (mm), when a cone cutter cut and the
    /// region was judged on them (oracle.md §3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fine_cell_mm: Option<f64>,
    /// Cells of those tiles; omitted when 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub fine_cells: u64,
    /// Laser programs (oracle.md §2b): the share of the drawing the beam burns, in % (drawn
    /// lines by length, filled regions by area), and the farthest a burning move strays from
    /// the drawing (mm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub laser_coverage_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub laser_off_track_mm: Option<f64>,
    /// The farthest the focus of a burning move near a projected line lies from the surface
    /// under it, for the pass that fits it best (mm; D159); omitted without projected lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub laser_focus_off_mm: Option<f64>,
    pub part_closed: bool,
    /// Informational; set by the caller (the oracle has no clock), excluded from goldens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_ms: Option<f64>,
}

/// One face's coverage on the tri-dexel rays (M6.8).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FaceCoverage {
    pub face: u32,
    /// `None` for a face no ray sampled (review of #604): it is listed, but its coverage is
    /// not known, and a per-face floor must not read it as covered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage_pct: Option<f64>,
    /// The stretches of the start outside the part that belong to the face.
    pub samples: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The tri-dexel's blind spot, stated in the report of a rotary setup (M6.8).
pub const BLIND_SPOT_TRI_DEXEL: &str = "Tri-dexel blind spot: a defect that no ray of the three \
    directions crosses is not seen; the rays stand one cell apart in each direction.";
fn is_zero_f64(n: &f64) -> bool {
    *n == 0.0
}

/// The heightmap's blind spot, stated in every report (oracle.md §2, step 3).
pub const BLIND_SPOT: &str = "Heightmap blind spot: a defect that contains no cell centre is \
missed by the grid. Gouges are also checked without the grid (exact part check); for leftover and \
coverage the blind spot remains (up to half a cell wide on walls parallel to the grid), and the \
achievable surface counts a strip up to half a cell diagonal wide along walls as out of the tool's \
reach.";

/// Findings listed per code; the rest are counted.
pub const MAX_LISTED_PER_CODE: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// True when no finding has severity `block`.
    pub pass: bool,
    /// The worst instances of every check: up to [`MAX_LISTED_PER_CODE`] per code, ordered by
    /// severity, code, then the largest value and the earliest location.
    pub findings: Vec<Finding>,
    /// Every finding by code, listed or not.
    pub counts: BTreeMap<&'static str, u64>,
    pub files: Vec<FileReport>,
    pub metrics: Metrics,
    /// The radial engagement per operation, when the caller named the operations
    /// ([`crate::verify_operations`]); omitted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engagement: Option<crate::engagement::EngagementReport>,
    /// The timing and the reconstructed pose path of every feed move that turns a rotary
    /// joint or runs in inverse time (`G93`), in program order (M7.6, oracle.md §2 step 2,
    /// "Rotary feeds"); omitted when there is none, so a 3-axis report is unchanged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<MoveRecord>,
    pub blind_spot: &'static str,
}

/// The least and the largest of `lo` and `hi` over `mean` (D156); `[0, 0]` for a mean that is
/// not a positive number.
pub(crate) fn spread(lo: f64, hi: f64, mean: f64) -> [f64; 2] {
    if mean.is_finite() && mean > 0.0 {
        [lo / mean, hi / mean]
    } else {
        [0.0, 0.0]
    }
}

/// One feed move's timing and path as the oracle reads them (M7.6). Speeds are the tool tip's
/// in the workpiece frame; the controller interpolates the joints linearly, so each joint's
/// rate is constant over the move.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MoveRecord {
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// `per_minute` (G94) or `inverse_time` (G93).
    pub feed_mode: &'static str,
    /// The F word as read (mm/min, or 1/min in inverse time).
    pub f: f64,
    /// How long the move takes as the controller reads F (minutes).
    pub minutes: f64,
    /// The tip's path length in the workpiece frame (mm).
    pub tip_length_mm: f64,
    /// The tip's speed: its length over the duration, and its least and largest value along
    /// the move (mm/min). The three are equal unless the tip's distance from the rotary axis
    /// or the share of the turn in its motion changes along the move.
    pub tip_speed_mm_min: f64,
    pub tip_speed_min_mm_min: f64,
    pub tip_speed_max_mm_min: f64,
    /// The per-point spread, reported as information (D156: M7's criterion judges the
    /// average): the least and the largest tip speed along the move over its average, `[low,
    /// high]`, `[1, 1]` where the speed is constant. 0 where the move takes no time.
    pub tip_speed_spread: [f64; 2],
    /// Each joint's rate by axis letter (mm/min, or degrees per minute for a rotary joint).
    pub joint_rates: BTreeMap<String, f64>,
    /// The poses along the move at equal steps of joint-space interpolation, ends included:
    /// the straight pieces between them lie within `path_error_mm` of the true tip path, and
    /// the tool axes interpolated along them within it of the true axis (radians times 1 mm).
    pub path: Vec<PathPoint>,
    /// `None` when the path could not be reconstructed; `path_missing` then says why.
    pub path_error_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_missing: Option<String>,
}

/// A tool pose of a [`MoveRecord`]'s path in the workpiece frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PathPoint {
    pub tip: [f64; 3],
    pub axis: [f64; 3],
}

impl Report {
    /// Deterministic JSON (struct fields in declaration order, maps sorted).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self)
            .unwrap_or_else(|e| format!("{{\"error\": \"report serialisation failed: {e}\"}}"))
    }

    /// The listed findings with `code`.
    pub fn with_code<'a>(&'a self, code: &'a str) -> impl Iterator<Item = &'a Finding> + 'a {
        self.findings.iter().filter(move |f| f.code == code)
    }

    pub fn count(&self, code: &str) -> u64 {
        self.counts.get(code).copied().unwrap_or(0)
    }

    pub fn blocking(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Block)
    }
}

fn order(a: &Finding, b: &Finding) -> std::cmp::Ordering {
    let va = a.value.unwrap_or(f64::NEG_INFINITY);
    let vb = b.value.unwrap_or(f64::NEG_INFINITY);
    vb.total_cmp(&va)
        .then(a.file.cmp(&b.file))
        .then(a.line.cmp(&b.line))
        .then(a.column.cmp(&b.column))
}

/// Collects findings with bounded memory: every finding is counted, the worst are kept.
#[derive(Debug, Default)]
pub(crate) struct Collector {
    listed: BTreeMap<&'static str, Vec<Finding>>,
    counts: BTreeMap<&'static str, u64>,
    blocked: bool,
    per_file: BTreeMap<usize, BTreeMap<&'static str, u64>>,
    blocked_files: BTreeMap<usize, bool>,
}

impl Collector {
    pub(crate) fn push(&mut self, f: Finding) {
        let c = self.counts.entry(f.code).or_insert(0);
        *c = c.saturating_add(1);
        let pc = self
            .per_file
            .entry(f.file)
            .or_default()
            .entry(f.code)
            .or_insert(0);
        *pc = pc.saturating_add(1);
        if f.severity == Severity::Block {
            self.blocked = true;
            self.blocked_files.insert(f.file, true);
        }
        let list = self.listed.entry(f.code).or_default();
        list.push(f);
        if list.len() >= 2 * MAX_LISTED_PER_CODE {
            list.sort_by(order);
            list.truncate(MAX_LISTED_PER_CODE);
        }
    }

    pub(crate) fn file_counts(&self, file: usize) -> BTreeMap<&'static str, u64> {
        self.per_file.get(&file).cloned().unwrap_or_default()
    }

    pub(crate) fn file_blocked(&self, file: usize) -> bool {
        self.blocked_files.get(&file).copied().unwrap_or(false)
    }

    pub(crate) fn finish(self) -> (bool, Vec<Finding>, BTreeMap<&'static str, u64>) {
        let mut all: Vec<Finding> = Vec::new();
        for (_, mut list) in self.listed {
            list.sort_by(order);
            list.truncate(MAX_LISTED_PER_CODE);
            all.extend(list);
        }
        all.sort_by(|a, b| {
            a.severity
                .cmp(&b.severity)
                .then(a.code.cmp(b.code))
                .then(order(a, b))
        });
        (!self.blocked, all, self.counts)
    }
}
