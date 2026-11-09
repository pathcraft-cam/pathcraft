//! Simulation playback in the 3D view (architecture §9.1, M2.6): the stock as the oracle
//! computed it after any step of the program, the tool at that step, and the path up to it.
//!
//! Everything here comes from the `sim.stock` registry command, which the shell runs: the
//! first call with the path and the steps, then stocks alone, a batch of steps per call
//! (`at_many`: the oracle sweeps the program once up to the furthest step asked), kept in a
//! [`StockCache`], so playing and stepping show the oracle's stock without a request per step.
//! Nothing here simulates: the stock is the oracle's, never the preview's. The parts are
//! GPU-independent and tested without one: [`SimData::from_value`] and
//! [`StockField::from_value`] decode and check the result, [`Player`] is the playback state
//! machine, [`StockPolicy`] decides when to ask, [`stock_batch`] for which steps and
//! [`StockState`] what the bar says of the stock shown, [`StockCache`] keeps the stocks, and
//! [`build_path`], [`field_mesh`] and [`tool_lines`] make the vertex data the GPU draws.
//!
//! Playback runs in machine time (M2e.3): `sim.stock` gives each segment's seconds and each
//! rest (dwell) from the cycle-time estimate the Verify tab shows, or by length over feed where
//! there is none, and [`Player`] moves the program's clock on by the frame's time × the speed
//! ([`SPEEDS`], `1×` real time). The step shown is the last one whose moves have all run by
//! then, and the tool moves along the segment it is on ([`SimData::pose_at_time`]), so a long
//! move plays smoothly; Back and Forward stay step by step. The bar shows the machine time as
//! elapsed / total ([`clock_text`]) beside the controls, in fixed-width digits.

use super::View3d;
use super::ViewAction;
use super::ViewState;
use super::buffers::LINE_VERTEX_BYTES;
use super::scene::Bounds;
use super::scene::PathPoint;
use super::scene::count;
use super::scene::field;
use super::scene::floats;
use super::scene::text;
use super::timeline::Timeline;
use super::timeline::TimelineSource;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::base64;
use pathcraft_engine::preview::MAX_SEGMENTS;
use pathcraft_engine::sim::ARC_FLAG;
use pathcraft_engine::sim::MAX_CELLS;
use pathcraft_engine::sim::seg;
use pathcraft_geom::m;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Line classes of the playback (palette entries next to the move classes 0…8).
pub const CLASS_SIM_RAPID: u32 = 9;
pub const CLASS_SIM_FEED: u32 = 10;
pub const CLASS_TOOL: u32 = 11;
/// A class no mask ever shows: the jump between files, which is not a move.
pub const CLASS_HIDDEN: u32 = 15;

/// The playback speeds offered: seconds of machine time per second of playback (`1×` is real
/// time): 1× to 20× for a typical job, 50× and 100× for programs of an hour or more.
pub const SPEEDS: [f64; 7] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
/// The speed playback starts with: 10× plays a typical job of 5 to 30 minutes in half a minute
/// to three, slow enough to follow the tool over a pass and to see each layer of material go,
/// fast enough not to wait for it; a short program (seconds) is better watched at 1× or 2×, a
/// long one at 50× or 100×.
pub const DEFAULT_SPEED: f64 = 10.0;

/// The playback bar's labels (M2b.22): the button one step on, the speed's choice and the
/// button that asks for the stock at the step shown.
pub const FORWARD: &str = "Forward";
pub const SPEED: &str = "Speed";
pub const REFRESH: &str = "Refresh stock";

/// Below this width of the bar, *Play* and *Pause* show their icons alone.
const NARROW: f32 = 480.0;
/// The playback bar's height before it was first laid out: the timeline and two rows.
const BAR_HEIGHT: f32 = 84.0;
/// The bar's background over the canvas: the app's, nearly opaque.
const BAR_FILL: egui::Color32 = egui::Color32::from_rgba_premultiplied(22, 25, 29, 235);

/// A speed as the speed's choice names it: `1×`, `20×`.
pub fn speed_text(speed: f64) -> String {
    format!("{speed}×")
}

/// A machine time on the playback's clock: `0:42`, `12:05`, `1:02:09` (whole seconds, cut
/// down, so the end reads the total).
pub fn time_text(seconds: f64) -> String {
    let whole = if seconds.is_finite() && seconds > 0.0 {
        // Saturates for times beyond u64 (no program runs that long).
        seconds.floor() as u64
    } else {
        0
    };
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The playback's clock: the machine time elapsed and the program's, `0:42 / 12:05`; the
/// elapsed time padded to the total's width, so the text keeps its width in a fixed-width font.
pub fn clock_text(elapsed: f64, total: f64) -> String {
    let total = time_text(total);
    let elapsed = time_text(elapsed);
    format!("{elapsed:>w$} / {total}", w = total.chars().count())
}

/// Where playback is, in words: the step of the steps, the operation it belongs to and its
/// file and line (`Step 12 of 340 · rough · Pocket · T1 line 25`).
pub fn step_text(p: &Playback, k: usize) -> String {
    let steps = p.player.steps();
    let Some((f, l)) = p.data.line_at(k) else {
        return format!("Step {k} of {steps} · before the first move");
    };
    let mut parts = vec![format!("Step {k} of {steps}")];
    if !p.timeline.labels.is_empty() {
        parts.push(
            p.timeline
                .op_at(k)
                .unwrap_or("between the operations")
                .to_owned(),
        );
    }
    let name = p.data.files.get(f).map_or("?", |f| f.name.as_str());
    parts.push(format!("{name} line {l}"));
    parts.join(" · ")
}

/// Most cells the view asks for: enough for a picture, small enough to rebuild on each step.
pub const VIEW_MAX_CELLS: usize = 1 << 18;

/// Most steps one stock request asks for (`at` and `at_many`; fewer when the grid's
/// `max_stocks` is smaller).
pub const BATCH: usize = 16;

/// Most stocks the view keeps (each at most [`VIEW_MAX_CELLS`] heights, 1 MB).
pub const CACHE_STOCKS: usize = 48;

/// Bytes of one stock vertex: position and normal (6 × f32), and 1.0 where the stock is cut
/// (below its top, or cut through inside the stock box), 0.0 where it is not.
pub const STOCK_VERTEX_BYTES: usize = 28;

/// Circle segments of the tool's outline.
const TOOL_SIDES: usize = 24;
/// Line vertices of the tool's outline: two circles and four lines along the axis.
pub const TOOL_VERTICES: usize = (2 * TOOL_SIDES + 4) * 2;

/// A file of the program, as `job.run` returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct SimFile {
    pub name: String,
    pub tool: Option<u32>,
}

/// A tool's size for drawing it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimTool {
    pub number: u32,
    pub diameter: f64,
    pub flute_length: f64,
}

/// What `sim.stock` returned with `include_path`: the program as the oracle read it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SimData {
    pub setup: String,
    /// Whether the oracle passed the program.
    pub pass: bool,
    pub files: Vec<SimFile>,
    pub tools: Vec<SimTool>,
    /// Segment `i` runs from `points[i]` to `points[i + 1]`.
    pub points: Vec<PathPoint>,
    pub classes: Vec<u8>,
    /// Per step: the segments run once it has, its file and its line.
    pub step_ends: Vec<u32>,
    pub step_files: Vec<u32>,
    pub step_lines: Vec<u32>,
    /// `(first step, T number)`, in step order.
    pub tool_changes: Vec<(usize, u32)>,
    /// The most stocks one `sim.stock` call returns for this grid.
    pub max_stocks: usize,
    /// Seconds of machine time each segment's motion takes.
    pub seconds: Vec<f32>,
    /// When the tool reaches point `i`, s (point 0 at 0): the segments' and the rests' times
    /// before it.
    pub arrive: Vec<f64>,
    /// Rests (dwells) by point: the tool stays this long, s, once it has reached it.
    pub waits: BTreeMap<usize, f64>,
    /// When the first `k` steps have run, s: 0, then when the tool reaches each step's last
    /// point. Shared with the [`Player`].
    pub step_times: Arc<[f64]>,
    /// The program's machine time, s.
    pub total: f64,
    /// Where the times do not come from the cycle-time estimate: why (length over feed).
    pub timing_note: Option<String>,
}

/// The oracle's stock after `at` steps, on the grid `sim.stock` returned.
#[derive(Debug, Clone, PartialEq)]
pub struct StockField {
    pub at: usize,
    pub nx: usize,
    pub ny: usize,
    pub stride: u32,
    pub cell: f64,
    pub origin: [f64; 2],
    pub bottom: f64,
    pub top: f64,
    /// Row-major (`j * nx + i`), each finite.
    pub heights: Vec<f32>,
}

/// Where playback is in the program, for the G-code tab to follow (`Shell::current_line`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackLine {
    pub setup: String,
    /// Index into the files of the setup's `job.run` result (one per tool for split files).
    pub file: usize,
    /// The file's name in the oracle's report (`T1`, …).
    pub name: String,
    pub tool: Option<u32>,
    /// 1-based line of the last step run.
    pub line: usize,
}

fn finite(v: &Value, path: &str, key: &str) -> Result<f64, String> {
    field(v, path, key)?
        .as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{path}/{key} is not a finite number"))
}

fn words(v: &Value, path: &str, key: &str, n: usize) -> Result<Vec<u32>, String> {
    let at = format!("{path}/{key}");
    let bytes = base64::decode(text(v, path, key)?).map_err(|e| format!("{at}: {e}"))?;
    if Some(bytes.len()) != n.checked_mul(4) {
        return Err(format!("{at}: {} bytes for {n} values", bytes.len()));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect())
}

/// The times of a `sim.stock` path, checked (each finite and not negative, a rest at a point of
/// the path), and what follows from them.
struct Clock {
    seconds: Vec<f32>,
    arrive: Vec<f64>,
    waits: BTreeMap<usize, f64>,
    step_times: Arc<[f64]>,
    total: f64,
    note: Option<String>,
}

impl Clock {
    fn from_value(path: &Value, n: usize, step_ends: &[u32]) -> Result<Clock, String> {
        let p = "/path";
        let key = format!("{p}/seconds_f32");
        let bytes =
            base64::decode(text(path, p, "seconds_f32")?).map_err(|e| format!("{key}: {e}"))?;
        if Some(bytes.len()) != n.checked_mul(4) {
            return Err(format!("{key}: {} bytes for {n} segments", bytes.len()));
        }
        let seconds = floats(&bytes, &key)?;
        if let Some(i) = seconds.iter().position(|&s| s < 0.0) {
            return Err(format!("{key}: segment {i} takes a negative time"));
        }
        let mut waits = BTreeMap::new();
        for (i, w) in field(path, p, "waits")?
            .as_array()
            .ok_or_else(|| format!("{p}/waits is not a list"))?
            .iter()
            .enumerate()
        {
            let q = format!("{p}/waits/{i}");
            let at = count(w, &q, "segments")?;
            let s = finite(w, &q, "seconds")?;
            if at > n || s < 0.0 {
                return Err(format!("{q}: {s} s after {at} of {n} segments"));
            }
            *waits.entry(at).or_insert(0.0) += s;
        }
        let mut arrive = Vec::with_capacity(n.saturating_add(1));
        let mut t = 0.0_f64;
        arrive.push(t);
        for (i, s) in seconds.iter().enumerate() {
            t += waits.get(&i).copied().unwrap_or(0.0) + f64::from(*s);
            arrive.push(t);
        }
        let total = t + waits.get(&n).copied().unwrap_or(0.0);
        if !total.is_finite() {
            return Err(format!("{p}: the times do not add up to a finite total"));
        }
        let mut step_times = Vec::with_capacity(step_ends.len().saturating_add(1));
        step_times.push(0.0);
        for &e in step_ends {
            step_times.push(arrive.get(e as usize).copied().unwrap_or(total));
        }
        let timing = field(path, p, "timing")?;
        let q = format!("{p}/timing");
        let note = match text(timing, &q, "model")? {
            "estimate" => None,
            "feed" => Some(format!(
                "each move's length over its programmed feed, rapids at {} mm/min, because there is no cycle-time estimate: {}",
                finite(timing, &q, "rapid_mm_min")?,
                text(timing, &q, "reason")?
            )),
            other => return Err(format!("{q}/model: unknown model {other}")),
        };
        Ok(Clock {
            seconds,
            arrive,
            waits,
            step_times: step_times.into(),
            total,
            note,
        })
    }
}

impl StockField {
    /// The stock of a `sim.stock` value; heights must be finite and the grid within the cap.
    pub fn from_value(v: &Value) -> Result<StockField, String> {
        let at = count(v, "", "at")?;
        let s = field(v, "", "stock")?;
        let p = "/stock";
        let nx = count(s, p, "nx")?;
        let ny = count(s, p, "ny")?;
        let n = nx
            .checked_mul(ny)
            .filter(|&n| n > 0 && n <= MAX_CELLS)
            .ok_or_else(|| format!("{p}: a grid of {nx} × {ny} cells"))?;
        let stride = u32::try_from(count(s, p, "stride")?)
            .ok()
            .filter(|&x| x > 0)
            .ok_or_else(|| format!("{p}/stride is not a stride"))?;
        let cell = finite(s, p, "cell_mm")?;
        let (bottom, top) = (finite(s, p, "bottom")?, finite(s, p, "top")?);
        if !(cell > 0.0 && bottom < top) {
            return Err(format!("{p}: cell {cell} mm, bottom {bottom}, top {top}"));
        }
        let o = field(s, p, "origin")?
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or_else(|| format!("{p}/origin is not a point"))?;
        let mut origin = [0.0; 2];
        for (x, q) in o.iter().zip(origin.iter_mut()) {
            *q = x
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("{p}/origin holds a non-finite number"))?;
        }
        let key = format!("{p}/heights_f32");
        let bytes =
            base64::decode(text(s, p, "heights_f32")?).map_err(|e| format!("{key}: {e}"))?;
        if Some(bytes.len()) != n.checked_mul(4) {
            return Err(format!("{key}: {} bytes for {n} cells", bytes.len()));
        }
        let heights = floats(&bytes, &key)?;
        Ok(StockField {
            at,
            nx,
            ny,
            stride,
            cell,
            origin,
            bottom,
            top,
            heights,
        })
    }

    /// Height of cell `(i, j)`; `None` outside the grid.
    pub fn height(&self, i: usize, j: usize) -> Option<f32> {
        if i >= self.nx || j >= self.ny {
            return None;
        }
        self.heights.get(j * self.nx + i).copied()
    }
}

impl SimData {
    /// The program of a `sim.stock` value with its path. Lengths, counts, classes, file
    /// indices and coordinates are checked: bad data is an error, never a panic.
    pub fn from_value(v: &Value) -> Result<SimData, String> {
        let steps = count(v, "", "steps")?;
        let mut files = Vec::new();
        for (i, f) in field(v, "", "files")?
            .as_array()
            .ok_or_else(|| "/files is not a list".to_owned())?
            .iter()
            .enumerate()
        {
            let p = format!("/files/{i}");
            files.push(SimFile {
                name: text(f, &p, "name")?.to_owned(),
                tool: match f.get("tool") {
                    Some(t) => Some(
                        t.as_u64()
                            .and_then(|t| u32::try_from(t).ok())
                            .ok_or_else(|| format!("{p}/tool is not a T number"))?,
                    ),
                    None => None,
                },
            });
        }
        let mut tools = Vec::new();
        for (i, t) in field(v, "", "tools")?
            .as_array()
            .ok_or_else(|| "/tools is not a list".to_owned())?
            .iter()
            .enumerate()
        {
            let p = format!("/tools/{i}");
            let tool = SimTool {
                number: u32::try_from(count(t, &p, "number")?)
                    .map_err(|_| format!("{p}/number is not a T number"))?,
                diameter: finite(t, &p, "diameter")?,
                flute_length: finite(t, &p, "flute_length")?,
            };
            if !(tool.diameter > 0.0 && tool.flute_length >= 0.0) {
                return Err(format!("{p}: not a tool size"));
            }
            tools.push(tool);
        }
        let p = "/path";
        let path = field(v, "", "path")?;
        let n = count(path, p, "segments")?;
        if n > MAX_SEGMENTS || steps > n {
            return Err(format!("{p}: {n} segments for {steps} steps"));
        }
        let key = format!("{p}/points_f32");
        let bytes =
            base64::decode(text(path, p, "points_f32")?).map_err(|e| format!("{key}: {e}"))?;
        if bytes.len() != (n + 1) * 24 {
            return Err(format!(
                "{key}: {} bytes, but {n} segments need {}",
                bytes.len(),
                (n + 1) * 24
            ));
        }
        let points = floats(&bytes, &key)?
            .as_chunks::<6>()
            .0
            .iter()
            .map(|&[x, y, z, i, j, k]| PathPoint {
                tip: [x, y, z],
                axis: [i, j, k],
            })
            .collect();
        let key = format!("{p}/classes_u8");
        let classes =
            base64::decode(text(path, p, "classes_u8")?).map_err(|e| format!("{key}: {e}"))?;
        if classes.len() != n {
            return Err(format!("{key}: {} classes for {n} segments", classes.len()));
        }
        if let Some((i, b)) = classes.iter().enumerate().find(|(_, b)| {
            let kind = **b & !ARC_FLAG;
            !(kind == seg::RAPID || kind == seg::FEED || kind == seg::JUMP)
        }) {
            return Err(format!("{key}: segment {i} has the unknown class {b}"));
        }
        let step_ends = words(path, p, "step_ends_u32", steps)?;
        if step_ends.windows(2).any(|w| w[0] > w[1]) || step_ends.iter().any(|&e| e as usize > n) {
            return Err(format!(
                "{p}/step_ends_u32: not in order within the {n} segments"
            ));
        }
        let step_files = words(path, p, "step_files_u32", steps)?;
        if let Some(f) = step_files.iter().find(|&&f| f as usize >= files.len()) {
            return Err(format!("{p}/step_files_u32: file {f} of {}", files.len()));
        }
        let step_lines = words(path, p, "step_lines_u32", steps)?;
        if step_lines.contains(&0) {
            return Err(format!("{p}/step_lines_u32: line 0"));
        }
        let mut tool_changes = Vec::new();
        for (i, c) in field(path, p, "tool_changes")?
            .as_array()
            .ok_or_else(|| format!("{p}/tool_changes is not a list"))?
            .iter()
            .enumerate()
        {
            let q = format!("{p}/tool_changes/{i}");
            let step = count(c, &q, "step")?;
            let tool = u32::try_from(count(c, &q, "tool")?)
                .map_err(|_| format!("{q}/tool is not a T number"))?;
            if step > steps || tool_changes.last().is_some_and(|&(s, _)| s > step) {
                return Err(format!("{q}: step {step} out of order"));
            }
            tool_changes.push((step, tool));
        }
        let max_stocks = count(v, "", "max_stocks")?;
        if max_stocks == 0 {
            return Err("/max_stocks: no stock per call".to_owned());
        }
        let clock = Clock::from_value(path, n, &step_ends)?;
        Ok(SimData {
            seconds: clock.seconds,
            arrive: clock.arrive,
            waits: clock.waits,
            step_times: clock.step_times,
            total: clock.total,
            timing_note: clock.note,
            max_stocks,
            setup: text(v, "", "setup")?.to_owned(),
            pass: field(v, "", "pass")?
                .as_bool()
                .ok_or_else(|| "/pass is not a boolean".to_owned())?,
            files,
            tools,
            points,
            classes,
            step_ends,
            step_files,
            step_lines,
            tool_changes,
        })
    }

    pub fn steps(&self) -> usize {
        self.step_ends.len()
    }

    /// Segments run after the first `k` steps.
    pub fn segments_at(&self, k: usize) -> usize {
        k.checked_sub(1)
            .and_then(|i| self.step_ends.get(i))
            .map_or(0, |&e| e as usize)
    }

    /// The tool tip and axis after the first `k` steps (the program start for 0).
    pub fn pose_at(&self, k: usize) -> Option<PathPoint> {
        self.points.get(self.segments_at(k)).copied()
    }

    /// The file and line of the last step run after `k` steps; `None` for 0.
    pub fn line_at(&self, k: usize) -> Option<(usize, usize)> {
        let i = k.checked_sub(1)?;
        let f = *self.step_files.get(i)? as usize;
        let l = *self.step_lines.get(i)? as usize;
        Some((f, l))
    }

    /// The step count at which playback shows line `line` (1-based) of file `file` run: just
    /// after the first step on that line, or, for a line without a move (a finding on a
    /// setting), after the last step before it; 0 when no step comes before it (M2b.13).
    pub fn step_of_line(&self, file: usize, line: usize) -> usize {
        let at = |i: usize| -> Option<(usize, usize)> {
            Some((
                *self.step_files.get(i)? as usize,
                *self.step_lines.get(i)? as usize,
            ))
        };
        let mut before = 0;
        for i in 0..self.steps() {
            let Some(here) = at(i) else { break };
            if here == (file, line) {
                return i + 1;
            }
            if here > (file, line) {
                break;
            }
            before = i + 1;
        }
        before
    }

    /// When the tool leaves point `i`, s: its arrival and any rest there.
    pub fn leave(&self, i: usize) -> f64 {
        let at = self.arrive.get(i).copied().unwrap_or(self.total);
        at + self.waits.get(&i).copied().unwrap_or(0.0)
    }

    /// The segments whose motion has ended by machine time `t`.
    pub fn segments_by(&self, t: f64) -> usize {
        self.arrive
            .partition_point(|&a| a <= t)
            .saturating_sub(1)
            .min(self.classes.len())
    }

    /// The tool tip and axis at machine time `t`: resting at a point, or along the segment it
    /// is on, in proportion to the segment's time (tip and axis interpolated linearly, as the
    /// path is drawn).
    pub fn pose_at_time(&self, t: f64) -> Option<PathPoint> {
        let i = self.segments_by(t);
        let at = *self.points.get(i)?;
        let start = self.leave(i);
        let Some(next) = self.points.get(i + 1) else {
            return Some(at);
        };
        let span = f64::from(self.seconds.get(i).copied().unwrap_or(0.0));
        if t <= start || span <= 0.0 {
            return Some(at);
        }
        let u = ((t - start) / span).clamp(0.0, 1.0) as f32;
        let lerp = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * u);
        Some(PathPoint {
            tip: lerp(at.tip, next.tip),
            axis: lerp(at.axis, next.axis),
        })
    }

    /// The tool loaded at step `k` (the one the next move cuts with).
    pub fn tool_at(&self, k: usize) -> Option<SimTool> {
        let step = k.saturating_sub(1);
        let t = self
            .tool_changes
            .iter()
            .take_while(|&&(s, _)| s <= step)
            .last()
            .map(|&(_, t)| t)?;
        self.tools.iter().find(|x| x.number == t).copied()
    }
}

/// The playback state machine: a position in `0..=steps` (the steps run), the machine time on
/// the program's clock, playing or paused, and a speed (machine seconds per second).
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// When the first `k` steps have run, s: `steps + 1` times, from 0, never decreasing.
    times: Arc<[f64]>,
    /// The program's machine time, s (at least the last step's).
    total: f64,
    position: usize,
    /// Machine time, s.
    time: f64,
    playing: bool,
    speed: f64,
}

impl Player {
    /// Paused at `position` (clamped to the steps), with steps of one second each.
    pub fn new(steps: usize, position: usize) -> Player {
        let times: Vec<f64> = (0..=steps).map(|k| k as f64).collect();
        Player::timed(times.into(), steps as f64, position)
    }

    /// Paused at `position` (clamped to the steps) on a program whose first `k` steps have run
    /// at `times[k]` (s) and which runs `total` s. Times that are not finite, decrease or do not
    /// start at 0 are taken as the nearest that do, so the clock never runs backwards.
    pub fn timed(times: Arc<[f64]>, total: f64, position: usize) -> Player {
        let mut last = 0.0_f64;
        let sound = times.first() == Some(&0.0)
            && times.iter().all(|&t| {
                let ok = t.is_finite() && t >= last;
                last = t;
                ok
            });
        let times: Arc<[f64]> = if sound {
            times
        } else {
            let mut last = 0.0_f64;
            let fixed: Vec<f64> = std::iter::once(0.0)
                .chain(times.iter().skip(1).map(|&t| {
                    if t.is_finite() && t > last {
                        last = t;
                    }
                    last
                }))
                .collect();
            fixed.into()
        };
        let end = times.last().copied().unwrap_or(0.0);
        let total = if total.is_finite() && total >= end {
            total
        } else {
            end
        };
        let mut p = Player {
            times,
            total,
            position: 0,
            time: 0.0,
            playing: false,
            speed: DEFAULT_SPEED,
        };
        p.seek(position);
        p
    }

    pub fn steps(&self) -> usize {
        self.times.len().saturating_sub(1)
    }

    pub fn position(&self) -> usize {
        self.position
    }

    /// The machine time on the program's clock, s.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// The program's machine time, s.
    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// When the first `k` steps have run, s (the end for `k` past the steps).
    pub fn time_of(&self, k: usize) -> f64 {
        self.times.get(k).copied().unwrap_or(self.total)
    }

    /// Whether the clock is where the step shown ends (paused by a step or a seek), not on
    /// the way to the next.
    pub fn at_step(&self) -> bool {
        self.time == self.time_of(self.position)
    }

    /// The steps run by machine time `t`: the last whose moves have all ended by then.
    pub fn position_at(&self, t: f64) -> usize {
        self.times
            .partition_point(|&x| x <= t)
            .saturating_sub(1)
            .min(self.steps())
    }

    /// The steps playing moves on in `wall` seconds at the speed (the stock policy's look
    /// ahead).
    pub fn steps_in(&self, wall: f64) -> usize {
        let t = self.time + wall * self.speed;
        if t.is_nan() {
            return 0;
        }
        self.position_at(t).saturating_sub(self.position)
    }

    /// Plays from the position, or from the start when at the end. Nothing to play without
    /// steps.
    pub fn play(&mut self) {
        if self.steps() == 0 {
            return;
        }
        if self.position >= self.steps() || self.time >= self.total {
            self.seek(0);
        }
        self.playing = true;
    }

    /// Stops the clock where it is.
    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    /// One step on, paused, at its end; stays at the end.
    pub fn step_forward(&mut self) {
        self.pause();
        self.seek(self.position.saturating_add(1));
    }

    /// One step back, paused, at its end; stays at the start.
    pub fn step_back(&mut self) {
        self.pause();
        self.seek(self.position.saturating_sub(1));
    }

    /// To the end of step `k`, clamped to the steps; playing goes on from there.
    pub fn seek(&mut self, k: usize) {
        self.position = k.min(self.steps());
        self.time = self.time_of(self.position);
    }

    pub fn to_start(&mut self) {
        self.pause();
        self.seek(0);
    }

    /// To the end of the program (after its last rest).
    pub fn to_end(&mut self) {
        self.pause();
        self.position = self.steps();
        self.time = self.total;
    }

    /// The speed, machine seconds per second; a value that is not finite or not above 0 is
    /// ignored.
    pub fn set_speed(&mut self, speed: f64) {
        if speed.is_finite() && speed > 0.0 {
            self.speed = speed;
        }
    }

    /// Moves the clock on by `dt` seconds × the speed, and the position to the last step run by
    /// then; stops at the end of the program. Returns whether the position changed.
    pub fn advance(&mut self, dt: f64) -> bool {
        if !self.playing || !(dt.is_finite() && dt > 0.0) {
            return false;
        }
        let before = self.position;
        let t = self.time + dt * self.speed;
        if t.is_finite() && t < self.total {
            self.time = t;
            self.position = self.position_at(t).max(self.position);
        } else {
            self.to_end();
        }
        self.position != before
    }
}

/// When to ask for stocks. A request runs the oracle over the program up to the furthest step
/// it asks for and holds the frame until it returns, so it asks for a batch ([`stock_batch`])
/// and the view keeps what comes back ([`StockCache`]). Paused, it asks once the position has
/// rested [`StockPolicy::SETTLE`] on a step without a stock; playing, once no stock is kept for
/// the next [`StockPolicy::gap`] steps, at most every [`StockPolicy::PLAY_INTERVAL`] seconds and
/// never more often than four times what the last request took. Once a request has taken longer
/// than [`StockPolicy::AUTO_MAX`], stocks are asked for only on the user's *Refresh stock* (a
/// long program: the oracle needs seconds); the stocks kept are still shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StockPolicy {
    /// When the position last changed, s (egui's clock).
    pub changed: f64,
    /// When the last request was made, s.
    pub requested: f64,
    /// How long the last request took, s: the time from the frame that made it to the next
    /// frame, which it held up (egui's clock; no wall clock is read).
    pub cost: f64,
    /// A request was made and its cost is measured on the next frame.
    pub measuring: bool,
    /// A position whose request failed: not asked again from there.
    pub failed: Option<usize>,
}

impl StockPolicy {
    /// Paused, the position must rest this long, s.
    pub const SETTLE: f64 = 0.15;
    /// Playing, the shortest time between requests, s.
    pub const PLAY_INTERVAL: f64 = 0.25;
    /// Requests that took longer than this, s, are not made automatically any more.
    pub const AUTO_MAX: f64 = 1.0;

    /// Whether stocks follow the position by themselves.
    pub fn automatic(&self) -> bool {
        self.cost <= Self::AUTO_MAX
    }

    /// The time between requests while playing, s.
    fn interval(&self) -> f64 {
        Self::PLAY_INTERVAL.max(4.0 * self.cost)
    }

    /// Playing, the steps between the stocks of one batch: `n` of them cover what playing
    /// moves on between two requests, so the stock shown changes every `gap` steps.
    pub fn gap(&self, player: &Player, n: usize) -> usize {
        let ahead = player.steps_in(self.interval()) as f64;
        let n = n.max(1) as f64;
        let g = (ahead / n).ceil();
        if g.is_finite() && g >= 1.0 {
            (g.min(player.steps().max(1) as f64)) as usize
        } else {
            1
        }
    }

    /// Whether to ask for stocks at `now`, with `shown` the step of the stock shown.
    pub fn want(
        &self,
        player: &Player,
        shown: usize,
        cache: &StockCache,
        n: usize,
        now: f64,
    ) -> bool {
        let k = player.position();
        if self.failed == Some(k) || !self.automatic() {
            return false;
        }
        if player.playing() {
            let end = k.saturating_add(self.gap(player, n)).min(player.steps());
            let covered = k >= player.steps() || cache.any_in(k + 1, end);
            !covered && now - self.requested >= self.interval()
        } else {
            k != shown && !cache.contains(k) && now - self.changed >= Self::SETTLE
        }
    }

    /// What the stock shown, the oracle's after `shown` steps, is to the position (M2e.4).
    /// Playing, stocks come every [`StockPolicy::gap`] steps (the clock's look-ahead over the
    /// time between requests, [`Player::steps_in`], over a batch), so the one shown is behind the
    /// position by less than a gap on most frames: that is the stock following, as current as
    /// paused on its step. Only a stock farther behind is late, so the bar's line does not
    /// change on every frame the position passes a step with a stock and the next without.
    pub fn stock_state(&self, player: &Player, shown: usize, n: usize) -> StockState {
        let k = player.position();
        let following = match k.checked_sub(shown) {
            Some(0) => true,
            Some(behind) => player.playing() && self.automatic() && behind < self.gap(player, n),
            None => false,
        };
        if following {
            StockState::Following
        } else if self.automatic() {
            StockState::Updating
        } else {
            StockState::OnDemand
        }
    }

    /// How long until [`StockPolicy::want`] may say yes, s (for a repaint).
    pub fn wait(&self, player: &Player, now: f64) -> f64 {
        let due = if player.playing() {
            self.requested + self.interval()
        } else {
            self.changed + Self::SETTLE
        };
        (due - now).max(0.0)
    }
}

/// What the playback bar says of the stock shown ([`StockPolicy::stock_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockState {
    /// The position's stock, or, playing, the one the stocks every gap steps put just behind it.
    Following,
    /// Late, and asked for by itself once the position settles or the next request is due.
    Updating,
    /// Late, and asked for only on *Refresh stock* (requests take too long to follow).
    OnDemand,
}

/// The steps to ask the oracle's stock for in one request at the position: playing, every
/// `gap` steps from the position on; paused, the position and the steps around it, nearest
/// first (Back and Step then find their stock kept). Never a step kept in `cache`, at most `n`,
/// each within `0..=steps`.
pub fn stock_batch(
    k: usize,
    steps: usize,
    playing: bool,
    gap: usize,
    n: usize,
    cache: &StockCache,
) -> Vec<usize> {
    let k = k.min(steps);
    let mut out = Vec::new();
    let take = |s: usize, out: &mut Vec<usize>| {
        if s <= steps && !cache.contains(s) && !out.contains(&s) {
            out.push(s);
        }
    };
    if playing {
        let gap = gap.max(1);
        let mut s = k;
        while s <= steps && out.len() < n {
            take(s, &mut out);
            s = match s.checked_add(gap) {
                Some(next) => next,
                None => break,
            };
        }
    } else {
        take(k, &mut out);
        for d in 1..=steps {
            if out.len() >= n || (d > k && k.saturating_add(d) > steps) {
                break;
            }
            take(k.saturating_add(d), &mut out);
            if out.len() < n
                && let Some(b) = k.checked_sub(d)
            {
                take(b, &mut out);
            }
        }
    }
    out.truncate(n);
    out
}

/// The oracle's stocks the view has, by step: at most [`CACHE_STOCKS`]; past that the ones
/// farthest from the position go (behind it first on a tie).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StockCache {
    stocks: BTreeMap<usize, StockField>,
}

impl StockCache {
    /// Keeps `s`, then drops the farthest from `position` beyond the cap.
    pub fn insert(&mut self, s: StockField, position: usize) {
        self.stocks.insert(s.at, s);
        while self.stocks.len() > CACHE_STOCKS {
            let far = self
                .stocks
                .keys()
                .copied()
                .max_by_key(|&k| (k.abs_diff(position), std::cmp::Reverse(k)));
            match far {
                Some(k) => {
                    self.stocks.remove(&k);
                }
                None => break,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.stocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stocks.is_empty()
    }

    pub fn contains(&self, k: usize) -> bool {
        self.stocks.contains_key(&k)
    }

    /// The steps kept, in order.
    pub fn steps(&self) -> impl Iterator<Item = usize> + '_ {
        self.stocks.keys().copied()
    }

    /// Whether a stock is kept for a step in `from..=to`.
    pub fn any_in(&self, from: usize, to: usize) -> bool {
        from <= to && self.stocks.range(from..=to).next().is_some()
    }

    /// The stock to show at step `k`: the latest kept at or before it.
    pub fn latest_until(&self, k: usize) -> Option<&StockField> {
        self.stocks.range(..=k).next_back().map(|(_, s)| s)
    }
}

/// The playback's line and mesh data, relative to the scene's origin like
/// [`super::buffers::SceneBuffers`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackBuffers {
    /// The path's points as line vertices; vertex `i` carries the class of segment `i`.
    pub path: Vec<u8>,
    pub path_vertices: u32,
    /// Index pairs, one per segment in program order, so the first `k` segments are the
    /// first `2k` indices.
    pub path_indices: Vec<u8>,
    /// The stock's top as a mesh ([`STOCK_VERTEX_BYTES`] per vertex) and its triangles.
    pub field: Vec<u8>,
    pub field_vertices: u32,
    pub field_indices: Vec<u8>,
    pub field_index_count: u32,
    /// Top and bottom of the stock relative to the origin (the colour ramp of cut stock).
    pub stock_z: [f32; 2],
}

fn class_of(b: u8) -> u32 {
    match b & !ARC_FLAG {
        seg::RAPID => CLASS_SIM_RAPID,
        seg::FEED => CLASS_SIM_FEED,
        _ => CLASS_HIDDEN,
    }
}

fn push_vertex(out: &mut Vec<u8>, p: [f64; 3], class: u32) {
    for v in p {
        out.extend_from_slice(&(v as f32).to_le_bytes());
    }
    out.extend_from_slice(&class.to_le_bytes());
}

/// The path as line vertices and index pairs; fails when it does not fit 32-bit indices.
pub fn build_path(
    data: &SimData,
    origin: [f64; 3],
    out: &mut PlaybackBuffers,
) -> Result<(), String> {
    let n = data.classes.len();
    let vertices = u32::try_from(data.points.len())
        .map_err(|_| "too many path points for the GPU's 32-bit indices".to_owned())?;
    let last = data.classes.last().copied().unwrap_or(seg::RAPID);
    out.path = Vec::with_capacity(data.points.len().saturating_mul(LINE_VERTEX_BYTES));
    for (i, p) in data.points.iter().enumerate() {
        let class = class_of(data.classes.get(i).copied().unwrap_or(last));
        push_vertex(
            &mut out.path,
            [0, 1, 2].map(|k| f64::from(p.tip[k]) - origin[k]),
            class,
        );
    }
    out.path_vertices = vertices;
    out.path_indices = Vec::with_capacity(n.saturating_mul(8));
    for i in 0..n as u32 {
        out.path_indices.extend_from_slice(&i.to_le_bytes());
        out.path_indices.extend_from_slice(&(i + 1).to_le_bytes());
    }
    Ok(())
}

/// The stock's top as a mesh through the cell centres, with normals from central
/// differences. Squares whose four corners hold no material (at the bottom) are left out, so
/// cut-through and outside cells show nothing; the edge of the material slopes down over one
/// cell. A vertex is marked cut where its cell is below the stock's top, or has no material
/// left inside `stock_box` (cut through); the stock's own sides stay uncut.
pub fn field_mesh(
    s: &StockField,
    origin: [f64; 3],
    stock_box: Option<Bounds>,
    out: &mut PlaybackBuffers,
) -> Result<(), String> {
    let n = s.nx.checked_mul(s.ny).ok_or("the grid is too large")?;
    let vertices = u32::try_from(n).map_err(|_| "too many stock cells for 32-bit indices")?;
    let bottom = s.bottom as f32;
    let h = |i: usize, j: usize| s.height(i, j).unwrap_or(bottom);
    out.field = Vec::with_capacity(n.saturating_mul(STOCK_VERTEX_BYTES));
    let top = s.top as f32;
    let inside = |x: f64, y: f64| {
        stock_box.is_some_and(|b| {
            (b.min[0]..=b.max[0]).contains(&x) && (b.min[1]..=b.max[1]).contains(&y)
        })
    };
    for j in 0..s.ny {
        for i in 0..s.nx {
            let x = s.origin[0] + i as f64 * s.cell;
            let y = s.origin[1] + j as f64 * s.cell;
            let z = f64::from(h(i, j));
            let dx = f64::from(h((i + 1).min(s.nx - 1), j) - h(i.saturating_sub(1), j));
            let dy = f64::from(h(i, (j + 1).min(s.ny - 1)) - h(i, j.saturating_sub(1)));
            let nrm = [-dx, -dy, 2.0 * s.cell];
            let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt();
            let nrm = if len > 0.0 {
                nrm.map(|v| v / len)
            } else {
                [0.0, 0.0, 1.0]
            };
            let hz = h(i, j);
            let cut = if hz > bottom { hz < top } else { inside(x, y) };
            for v in [x - origin[0], y - origin[1], z - origin[2]]
                .into_iter()
                .chain(nrm)
                .chain([if cut { 1.0 } else { 0.0 }])
            {
                out.field.extend_from_slice(&(v as f32).to_le_bytes());
            }
        }
    }
    out.field_vertices = vertices;
    out.field_indices = Vec::new();
    let mut count = 0u32;
    for j in 0..s.ny.saturating_sub(1) {
        for i in 0..s.nx.saturating_sub(1) {
            if [h(i, j), h(i + 1, j), h(i, j + 1), h(i + 1, j + 1)]
                .iter()
                .all(|&z| z <= bottom)
            {
                continue;
            }
            let a = (j * s.nx + i) as u32;
            let b = a + 1;
            let c = a + s.nx as u32;
            let d = c + 1;
            for k in [a, b, d, a, d, c] {
                out.field_indices.extend_from_slice(&k.to_le_bytes());
            }
            count = count.checked_add(6).ok_or("too many stock triangles")?;
        }
    }
    out.field_index_count = count;
    out.stock_z = [(s.top - origin[2]) as f32, (s.bottom - origin[2]) as f32];
    Ok(())
}

/// The tool's outline at a pose: circles at the tip and at the top of the flutes, joined by
/// four lines along the tool axis (rule 7: the axis is the pose's, never assumed +Z). Line
/// vertices relative to `origin`, [`TOOL_VERTICES`] of them.
pub fn tool_lines(pose: PathPoint, tool: SimTool, origin: [f64; 3]) -> Vec<u8> {
    let tip = [0, 1, 2].map(|k| f64::from(pose.tip[k]) - origin[k]);
    let mut a = pose.axis.map(f64::from);
    let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    a = if len > 0.0 && len.is_finite() {
        a.map(|v| v / len)
    } else {
        [0.0, 0.0, 1.0]
    };
    // Two unit vectors across the axis.
    let helper = if a[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let mut u = cross(a, helper);
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1e-12);
    u = u.map(|x| x / ul);
    let v = cross(a, u);
    let r = tool.diameter / 2.0;
    let top = tool.flute_length.max(tool.diameter);
    let at = |angle: f64, h: f64| -> [f64; 3] {
        let (c, s) = (m::cos(angle), m::sin(angle));
        [0, 1, 2].map(|k| tip[k] + (u[k] * c + v[k] * s) * r + a[k] * h)
    };
    let step = 2.0 * m::PI / TOOL_SIDES as f64;
    let mut out = Vec::with_capacity(TOOL_VERTICES * LINE_VERTEX_BYTES);
    for h in [0.0, top] {
        for i in 0..TOOL_SIDES {
            push_vertex(&mut out, at(i as f64 * step, h), CLASS_TOOL);
            push_vertex(&mut out, at((i + 1) as f64 * step, h), CLASS_TOOL);
        }
    }
    for i in 0..4 {
        let angle = i as f64 * m::PI / 2.0;
        push_vertex(&mut out, at(angle, 0.0), CLASS_TOOL);
        push_vertex(&mut out, at(angle, top), CLASS_TOOL);
    }
    out
}

/// A loaded playback: the program, the player, the stock shown and its buffers.
#[derive(Debug, Clone)]
pub struct Playback {
    pub data: SimData,
    pub player: Player,
    pub policy: StockPolicy,
    /// The stock shown: the oracle's after `stock.at` steps.
    pub stock: StockField,
    /// The stocks the oracle returned, by step.
    pub cache: StockCache,
    pub buffers: Arc<PlaybackBuffers>,
    /// The scene origin the buffers are relative to.
    pub origin: [f64; 3],
    /// The scene's stock box (where a cell without material was cut through).
    pub stock_box: Option<Bounds>,
    pub generation: u64,
    /// The last stock request that failed, with its error.
    pub error: Option<String>,
    pub show_field: bool,
    /// The steps split by operation, with the findings marked (M2b.22).
    pub timeline: Timeline,
    /// The bar's height as laid out last frame, points; 0 before the first.
    pub bar_height: f32,
}

impl Playback {
    fn build(
        data: &SimData,
        stock: &StockField,
        origin: [f64; 3],
        stock_box: Option<Bounds>,
    ) -> Result<PlaybackBuffers, String> {
        let mut b = PlaybackBuffers::default();
        build_path(data, origin, &mut b)?;
        field_mesh(stock, origin, stock_box, &mut b)?;
        Ok(b)
    }

    /// The tool's pose: at the step shown's end when the clock is there (Back, Forward, a
    /// seek), else where the clock has it on its way ([`SimData::pose_at_time`]).
    pub fn tool_pose(&self) -> Option<PathPoint> {
        if self.player.at_step() {
            self.data.pose_at(self.player.position())
        } else {
            self.data.pose_at_time(self.player.time())
        }
    }

    /// The segments of the path drawn: those of the steps run, or, on the way to the next
    /// step, every one whose motion has ended.
    pub fn segments_shown(&self) -> usize {
        let k = self.player.position();
        if self.player.at_step() {
            self.data.segments_at(k)
        } else {
            self.data
                .segments_by(self.player.time())
                .max(self.data.segments_at(k))
        }
    }

    /// Steps per stock request: [`BATCH`], or fewer when the grid allows fewer.
    pub fn batch_size(&self) -> usize {
        BATCH.min(self.data.max_stocks).max(1)
    }

    /// The steps the next stock request asks for at the position.
    pub fn next_batch(&self) -> Vec<usize> {
        let n = self.batch_size();
        stock_batch(
            self.player.position(),
            self.player.steps(),
            self.player.playing(),
            self.policy.gap(&self.player, n),
            n,
            &self.cache,
        )
    }

    /// Shows the kept stock nearest at or before the position, when it is nearer than the one
    /// shown (or the one shown is past the position). Returns whether the shown stock changed.
    fn show_kept(&mut self, generation: &mut u64) -> bool {
        let k = self.player.position();
        let Some(best) = self.cache.latest_until(k) else {
            return false;
        };
        let shown = self.stock.at;
        if best.at == shown || (shown <= k && best.at < shown) {
            return false;
        }
        let mut b = (*self.buffers).clone();
        match field_mesh(best, self.origin, self.stock_box, &mut b) {
            Ok(()) => {
                self.stock = best.clone();
                self.buffers = Arc::new(b);
                *generation = generation.wrapping_add(1);
                self.generation = *generation;
                true
            }
            Err(e) => {
                self.error = Some(format!("the stock at step {} does not draw: {e}", best.at));
                false
            }
        }
    }
}

impl View3d {
    pub fn playback(&self) -> Option<&Playback> {
        self.playback.as_deref()
    }

    pub fn playback_mut(&mut self) -> Option<&mut Playback> {
        self.playback.as_deref_mut()
    }

    /// The problem of the last `sim.stock` that did not load, if any.
    pub fn playback_error(&self) -> Option<&str> {
        self.sim_error.as_deref()
    }

    /// Ends the playback (the program it shows changed, or the user closed it).
    pub fn clear_playback(&mut self) {
        self.playback = None;
        self.sim_error = None;
        self.drop_playback_pick();
    }

    /// A segment picked on the playback path belongs to that playback (M2b.6).
    fn drop_playback_pick(&mut self) {
        if self
            .selection
            .segment
            .as_ref()
            .is_some_and(|s| s.step.is_some())
        {
            self.selection.segment = None;
        }
        self.hover = None;
        self.hover_key = None;
        if let Some(pick) = self.pick.as_mut() {
            pick.set_playback(None);
        }
    }

    /// The scene's origin and stock box.
    pub(super) fn origin(&self) -> Option<([f64; 3], Option<Bounds>)> {
        match &self.state {
            ViewState::Ready(l) => Some((l.buffers.origin, l.stock)),
            _ => None,
        }
    }

    /// Takes the first `sim.stock` result (with the path); playback starts paused at the step
    /// its stock is for. An error, or a result that does not decode, is shown, never drawn.
    pub fn load_playback(&mut self, result: Result<Value, CommandError>) {
        self.playback = None;
        self.sim_error = None;
        self.drop_playback_pick();
        let loaded = result
            .map_err(|e| format!("{}: {}", e.code, e.message))
            .and_then(|v| {
                let value = v.get("value").ok_or("the result has no value")?;
                let data = SimData::from_value(value)?;
                let stock = StockField::from_value(value)?;
                Ok((data, stock))
            })
            .and_then(|(data, stock)| self.open_playback(data, stock));
        if let Err(e) = loaded {
            self.sim_error = Some(format!("the simulation does not load: {e}"));
        }
    }

    /// Opens playback of `data` with `stock` shown, paused at the step the stock is for (a
    /// `sim.stock` result with its path, decoded).
    pub(super) fn open_playback(&mut self, data: SimData, stock: StockField) -> Result<(), String> {
        self.playback = None;
        self.sim_error = None;
        self.drop_playback_pick();
        if stock.at > data.steps() {
            return Err(format!("stock at step {} of {}", stock.at, data.steps()));
        }
        let (origin, stock_box) = self.origin().ok_or("the view has no scene")?;
        let buffers = Playback::build(&data, &stock, origin, stock_box)?;
        self.generation = self.generation.wrapping_add(1);
        let player = Player::timed(Arc::clone(&data.step_times), data.total, stock.at);
        let mut cache = StockCache::default();
        cache.insert(stock.clone(), player.position());
        let timeline = Timeline::build(&data, self.timeline_source.as_deref());
        self.playback = Some(Box::new(Playback {
            cache,
            data,
            player,
            policy: StockPolicy {
                changed: self.now,
                requested: self.now,
                ..StockPolicy::default()
            },
            stock,
            buffers: Arc::new(buffers),
            origin,
            stock_box,
            generation: self.generation,
            error: None,
            show_field: true,
            timeline,
            bar_height: 0.0,
        }));
        if let (Some(pick), Some(p)) = (self.pick.as_mut(), self.playback.as_deref()) {
            pick.set_playback(Some(&p.data));
        }
        Ok(())
    }

    /// Takes a stock-only `sim.stock` result for the steps `asked` (`at`, then `at_many`):
    /// every stock is kept and the nearest at or before the position is shown. A result for
    /// other steps or another program is refused whole and said, never kept in part.
    pub fn load_stocks(&mut self, asked: &[usize], result: Result<Value, CommandError>) {
        let now = self.now;
        let Some(p) = self.playback.as_deref_mut() else {
            return;
        };
        p.policy.requested = now;
        p.policy.measuring = true;
        let steps_asked = asked
            .iter()
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let stocks = result
            .map_err(|e| format!("{}: {}", e.code, e.message))
            .and_then(|v| {
                let value = v.get("value").ok_or("the result has no value")?;
                let steps = count(value, "", "steps")?;
                if steps != p.data.steps() {
                    return Err(format!(
                        "the program changed ({steps} steps, not {}); simulate it again",
                        p.data.steps()
                    ));
                }
                let mut got = vec![StockField::from_value(value)?];
                if let Some(more) = value.get("stocks") {
                    let more = more.as_array().ok_or("/stocks is not a list")?;
                    for (i, m) in more.iter().enumerate() {
                        got.push(StockField::from_value(m).map_err(|e| format!("/stocks/{i}{e}"))?);
                    }
                }
                let at: Vec<usize> = got.iter().map(|s| s.at).collect();
                if at != asked {
                    let at = at.iter().map(|k| k.to_string()).collect::<Vec<_>>();
                    return Err(format!(
                        "asked for step {steps_asked}, got step {}",
                        at.join(", ")
                    ));
                }
                Ok(got)
            });
        match stocks {
            Ok(got) => {
                let position = p.player.position();
                for s in got {
                    p.cache.insert(s, position);
                }
                p.error = None;
                p.policy.failed = None;
                p.show_kept(&mut self.generation);
            }
            Err(e) => {
                p.policy.failed = Some(p.player.position());
                p.error = Some(format!(
                    "the stocks at steps {steps_asked} do not load: {e}"
                ));
            }
        }
    }

    /// Where playback is, for the G-code tab: the file and line of the last step run.
    pub fn current_line(&self) -> Option<PlaybackLine> {
        let p = self.playback.as_deref()?;
        let (file, line) = p.data.line_at(p.player.position())?;
        let f = p.data.files.get(file)?;
        Some(PlaybackLine {
            setup: p.data.setup.clone(),
            file,
            name: f.name.clone(),
            tool: f.tool,
            line,
        })
    }

    /// Rebuilds the buffers when the scene's origin moved (the scene was reloaded).
    pub(super) fn follow_origin(&mut self) {
        let Some((origin, stock_box)) = self.origin() else {
            self.playback = None;
            return;
        };
        let Some(p) = self.playback.as_deref_mut() else {
            return;
        };
        if p.origin == origin && p.stock_box == stock_box {
            return;
        }
        match Playback::build(&p.data, &p.stock, origin, stock_box) {
            Ok(b) => {
                p.buffers = Arc::new(b);
                p.origin = origin;
                p.stock_box = stock_box;
                self.generation = self.generation.wrapping_add(1);
                p.generation = self.generation;
            }
            Err(e) => {
                self.sim_error = Some(format!("the simulation does not load: {e}"));
                self.playback = None;
            }
        }
    }

    /// Why the last *Simulate* did not open a playback, in the rows above the canvas.
    pub(super) fn playback_error_ui(&self, ui: &mut Ui) {
        if let Some(e) = &self.sim_error {
            ui.colored_label(ui.visuals().error_fg_color, e.clone());
        }
    }

    /// What the shell knows of the selected setup's last calculation for the playback's
    /// timeline (M2b.22): the lines each operation wrote and the findings at lines. An open
    /// playback's timeline follows it.
    pub fn set_timeline_source(&mut self, source: Option<TimelineSource>) {
        if self.timeline_source.as_deref() == source.as_ref() {
            return;
        }
        self.timeline_source = source.map(Arc::new);
        if let Some(p) = self.playback.as_deref_mut() {
            p.timeline = Timeline::build(&p.data, self.timeline_source.as_deref());
        }
    }

    /// The playback bar over the bottom of the canvas `canvas` (M2b.22, review findings S1 and
    /// S2): the timeline split by operation, the controls (start, back, play or pause, forward,
    /// end, the speed, the simulated stock, close), and the step and the stock shown. Advances
    /// playing by the frame's time and returns the steps whose stocks to ask for.
    pub(super) fn playback_bar(&mut self, ui: &mut Ui, canvas: egui::Rect) -> Option<ViewAction> {
        use crate::icons::Icon;
        use crate::theme::ActionButton;
        let (now, dt) = ui.input(|i| (i.time, f64::from(i.stable_dt)));
        self.now = now;
        let p = self.playback.as_deref_mut()?;
        if p.policy.measuring {
            p.policy.measuring = false;
            let cost = now - p.policy.requested;
            p.policy.cost = if cost.is_finite() { cost.max(0.0) } else { 0.0 };
        }
        let before = p.player.position();
        // A frame held up by a stock request does not jump playback ahead.
        p.player.advance(dt.min(0.25));
        // Laid out at the height it took last frame; a frame that finds another height is laid
        // out again (`request_discard`).
        let height = if p.bar_height > 0.0 {
            p.bar_height
        } else {
            BAR_HEIGHT
        };
        let bar = egui::Rect::from_min_max(
            egui::pos2(canvas.left(), canvas.bottom() - height.min(canvas.height())),
            canvas.max,
        );
        // The bar takes the pointer over all of it: the canvas below neither orbits nor picks
        // through it.
        ui.interact(
            bar,
            ui.scope_id().with("playback_bar"),
            egui::Sense::click_and_drag(),
        );
        ui.painter()
            .with_clip_rect(canvas)
            .rect_filled(bar, 0.0, BAR_FILL);
        let margin = egui::vec2(crate::theme::space::M, crate::theme::space::S);
        let mut bar_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("playback_bar")
                .max_rect(bar.shrink2(margin))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        bar_ui.set_clip_rect(canvas);
        let ui = &mut bar_ui;
        let mut close = false;
        // The timeline across the bar, *Close playback* at its end.
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        let rtl = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(row, rtl, |ui| {
            if ui
                .add(ActionButton::icon_only(Icon::Close, "Close playback"))
                .on_hover_text("Close the playback: the view shows the toolpath again")
                .clicked()
            {
                close = true;
            }
            if let Some(k) = super::timeline::timeline_ui(ui, &p.timeline, p.player.position()) {
                p.player.seek(k);
            }
        });
        // Below a width that holds them in a row, *Play* shows its icon alone.
        let narrow = ui.available_width() < NARROW;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ActionButton::icon_only(Icon::Start, "Start"))
                .on_hover_text("Go to the start: the stock before the first move")
                .clicked()
            {
                p.player.to_start();
            }
            if ui
                .add(ActionButton::icon_only(Icon::Back, "Back"))
                .on_hover_text(crate::actions::with_shortcut(
                    ui.ctx(),
                    "Back one step",
                    "Back",
                ))
                .clicked()
            {
                p.player.step_back();
            }
            let (play, icon, hover) = if p.player.playing() {
                ("Pause", Icon::Pause, "Pause the playback")
            } else {
                ("Play", Icon::Play, "Play the program from the step shown")
            };
            let button = if narrow {
                ActionButton::icon_only(icon, play)
            } else {
                ActionButton::new(play).icon(icon)
            };
            if ui
                .add(button.primary())
                .on_hover_text(crate::actions::with_shortcut(ui.ctx(), hover, play))
                .clicked()
            {
                p.player.toggle();
            }
            if ui
                .add(ActionButton::icon_only(Icon::Step, FORWARD))
                .on_hover_text(crate::actions::with_shortcut(
                    ui.ctx(),
                    "Forward one step",
                    FORWARD,
                ))
                .clicked()
            {
                p.player.step_forward();
            }
            if ui
                .add(ActionButton::icon_only(Icon::End, "End"))
                .on_hover_text("Go to the end: the stock after the last move")
                .clicked()
            {
                p.player.to_end();
            }
            // The machine time in fixed-width digits, so the row does not move as it runs.
            let clock = clock_text(p.player.time(), p.player.total());
            let source = match &p.data.timing_note {
                None => "from the cycle-time estimate, as the Verify tab shows it".to_owned(),
                Some(note) => format!("by {note}"),
            };
            ui.add(egui::Label::new(egui::RichText::new(clock).monospace()))
                .on_hover_text(format!(
                    "Machine time: elapsed / total, {source}; tool changes and pauses are not timed"
                ));
            crate::theme::divider(ui);
            let mut speed = p.player.speed();
            let r = egui::ComboBox::from_id_salt("playback_speed")
                .selected_text(speed_text(speed))
                .show_ui(ui, |ui| {
                    for s in SPEEDS {
                        ui.selectable_value(&mut speed, s, speed_text(s));
                    }
                })
                .response
                .on_hover_text(
                    "Speed: how many seconds of machine time play in a second (1× is real time)",
                );
            let shown = speed_text(speed);
            r.widget_info(move || {
                let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, SPEED);
                info.current_text_value = Some(shown.clone());
                info
            });
            p.player.set_speed(speed);
            ui.checkbox(&mut p.show_field, "Simulated stock")
                .on_hover_text("Show the stock as the verifier simulated it after the step shown");
        });
        let k = p.player.position();
        if k != before {
            p.policy.changed = now;
        }
        p.show_kept(&mut self.generation);
        // One line: where playback is, which step the stock is for, and the verdict on a
        // failing program, cut at the bar's width with the whole of it in its tooltip. The text
        // starts at the bar's left edge and *Refresh stock*, when the stock is late, sits at the
        // right end, so the text stays put when the button comes or goes (M2e.4).
        let mut update = false;
        let n = p.batch_size();
        let state = p.policy.stock_state(&p.player, p.stock.at, n);
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, rtl, |ui| {
            let mut parts = vec![(step_text(p, k), crate::theme::color::TEXT)];
            let note = match state {
                StockState::Following => None,
                StockState::Updating => Some("updating"),
                StockState::OnDemand => Some("not this step"),
            };
            if let Some(note) = note {
                parts.push((
                    format!("Stock after step {} ({note})", p.stock.at),
                    crate::theme::color::WARNING,
                ));
                let r = ui
                    .add(ActionButton::new(REFRESH).icon(Icon::Reload))
                    .on_hover_text(format!(
                        "Ask the verifier for the stock after step {k} and up to {} steps around or ahead of it, in one pass (sim.stock); the last request took {:.1} s",
                        n - 1,
                        p.policy.cost
                    ));
                if r.clicked() {
                    update = true;
                }
            } else {
                parts.push((
                    format!("Stock after step {}", p.stock.at),
                    crate::theme::color::LABEL,
                ));
            }
            if !p.data.pass {
                parts.push((
                    "This program failed verification".to_owned(),
                    crate::theme::color::ERROR,
                ));
            }
            let font = egui::TextStyle::Body.resolve(ui.style());
            let mut job = egui::text::LayoutJob::default();
            for (i, (text, color)) in parts.iter().enumerate() {
                if i > 0 {
                    job.append(" · ", 0.0, egui::TextFormat::simple(font.clone(), crate::theme::color::HINT));
                }
                job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *color));
            }
            let whole = job.text.clone();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(job).truncate())
                    .on_hover_text(whole);
            });
        });
        if let Some(e) = &p.error {
            ui.colored_label(ui.visuals().error_fg_color, e.clone());
        }
        let used = ui.min_rect().height() + 2.0 * margin.y;
        if (used - p.bar_height).abs() > 0.5 {
            p.bar_height = used;
            ui.ctx()
                .request_discard("the playback bar's height changed");
        }
        if close {
            self.clear_playback();
            return None;
        }
        if p.player.playing() {
            ui.ctx().request_repaint();
        }
        let want = update
            || p.policy
                .want(&p.player, p.stock.at, &p.cache, p.batch_size(), now);
        let batch = if want { p.next_batch() } else { Vec::new() };
        if batch.is_empty() && p.stock.at != k && p.policy.failed != Some(k) && p.policy.automatic()
        {
            let wait = p.policy.wait(&p.player, now);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(wait.min(1.0)));
        }
        (!batch.is_empty()).then_some(ViewAction::SimStock(batch))
    }

    /// What the GPU draws of the playback this frame.
    #[cfg(feature = "wgpu")]
    pub(super) fn playback_frame(&self) -> Option<super::gpu::PlaybackFrame> {
        let Some(p) = self.playback.as_deref() else {
            // A failing program outside its playback (M2b.13): its whole path, no stock, no
            // tool; the palette dims it.
            let f = self.failed.as_ref()?;
            return Some(super::gpu::PlaybackFrame {
                generation: f.generation,
                buffers: Arc::clone(&f.buffers),
                path_segments: u32::try_from(f.program.data.classes.len()).unwrap_or(u32::MAX),
                show_field: false,
                tool: Vec::new(),
                on_top: true,
            });
        };
        let k = p.player.position();
        let tool = match (p.tool_pose(), p.data.tool_at(k)) {
            (Some(pose), Some(t)) => tool_lines(pose, t, p.origin),
            _ => Vec::new(),
        };
        Some(super::gpu::PlaybackFrame {
            generation: p.generation,
            buffers: Arc::clone(&p.buffers),
            path_segments: u32::try_from(p.segments_shown()).unwrap_or(u32::MAX),
            show_field: p.show_field,
            tool,
            // A failing program's path and tool over the part, which hides a gouge (M2b.13).
            on_top: !p.data.pass,
        })
    }
}
