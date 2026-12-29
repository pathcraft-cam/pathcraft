//! Simulation playback in the 3D view (architecture §9.1, M2.6): the stock as the oracle
//! computed it after any step of the program, the tool at that step, and the path up to it.
//!
//! Everything here comes from registry commands, which the shell runs: `sim.stock` once with
//! the path, the steps and the stock at the step playback opens on, then `sim.advance` as the
//! step shown moves (M2e.2): the engine keeps the oracle's resumable stock simulation and
//! returns only the cells that changed since the stock the view has, which [`StockField::apply`]
//! writes into the grid and [`update_field_mesh`] into the rows of the mesh around them; the GPU
//! rewrites only those rows ([`FieldFrame`]). Nothing here simulates: the stock is the oracle's,
//! never the preview's. The parts are GPU-independent and tested without one:
//! [`SimData::from_value`], [`StockField::from_value`] and [`StockChange::from_value`] decode and
//! check the results, [`Player`] is the playback state machine, [`Pace`] what the bar says of a
//! speed the stock cannot keep up with, and [`build_path`], [`field_mesh`] and [`tool_lines`]
//! make the vertex data the GPU draws.
//!
//! Playback runs in machine time (M2e.3): `sim.stock` gives each segment's seconds and each
//! rest (dwell) from the cycle-time estimate the Verify tab shows, or by length over feed where
//! there is none, and [`Player`] moves the program's clock on by the frame's time × the speed
//! ([`SPEEDS`], `1×` real time). The step shown is the last one whose moves have all run by
//! then, and the tool moves along the segment it is on ([`SimData::pose_at_time`]), so a long
//! move plays smoothly; Back and Forward stay step by step. The bar shows the machine time as
//! elapsed / total ([`clock_text`]) beside the controls, in fixed-width digits.
//!
//! The stock follows the clock (M2e.2). Each frame the shell moves the clock on, then asks for
//! the stock at the new step, in calls of [`Playback::chunk`] steps for at most
//! [`STOCK_BUDGET`] of the frame (measured with the front end's `WorkClock`; without one, one
//! call reaches the step). When the stock could not get there, the clock waits at the end of the
//! step the stock has ([`Player::hold`]), so the tool and the stock stay in step and the speed
//! played is what the stock allows, which the bar says (`10× (limited to 6×)`, [`Pace`]). A
//! step moved by a control (Back, Forward, Start, End, the timeline, a located finding) gets its
//! stock in the same frame, from the engine's keyframes going back.

use super::View3d;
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
use super::tridexel;
use super::tridexel::RegionDraw;
use egui::Ui;
use pathcraft_engine::CommandError;
use pathcraft_engine::base64;
use pathcraft_engine::preview::MAX_SEGMENTS;
use pathcraft_engine::preview::MoveClass;
use pathcraft_engine::sim::ARC_FLAG;
use pathcraft_engine::sim::MAX_CELLS;
use pathcraft_engine::sim::NO_MOVE;
use pathcraft_engine::sim::seg;
use pathcraft_engine::sim_region::RegionColumns;
use pathcraft_geom::m;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// Line classes of the playback (palette entries next to the move classes 0…8): the tool,
/// and the path's moves from [`CLASS_SIM_BASE`] on, one per move class ([`sim_class`]).
pub const CLASS_TOOL: u32 = 11;
/// A class no mask ever shows: the jump between files, which is not a move.
pub const CLASS_HIDDEN: u32 = 12;
/// The first of the path's classes: [`sim_class`] of a move class is this plus its id.
pub const CLASS_SIM_BASE: u32 = 16;

/// The line class of the playback's path for a move of class `c` (M2l.8): coloured as the
/// preview colours `c`, and hidden with it, yet a class of its own, so the preview's classes
/// stay hidden or dimmed apart from it.
pub fn sim_class(c: MoveClass) -> u32 {
    CLASS_SIM_BASE + u32::from(c.id())
}

/// Every class of the playback's path.
pub fn sim_classes() -> impl Iterator<Item = u32> {
    MoveClass::ALL.into_iter().map(sim_class)
}

/// The playback speeds offered: seconds of machine time per second of playback (`1×` is real
/// time): 1× to 20× for a typical job, 50× and 100× for programs of an hour or more.
pub const SPEEDS: [f64; 7] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
/// The speed playback starts with: 10× plays a typical job of 5 to 30 minutes in half a minute
/// to three, slow enough to follow the tool over a pass and to see each layer of material go,
/// fast enough not to wait for it; a short program (seconds) is better watched at 1× or 2×, a
/// long one at 50× or 100×.
pub const DEFAULT_SPEED: f64 = 10.0;

/// The playback bar's labels (M2b.22): the button one step on and the speed's choice.
pub const FORWARD: &str = "Forward";
pub const SPEED: &str = "Speed";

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

/// The time of a frame the stock may take while playing, s: half a frame at 60 Hz, leaving the
/// rest for the mesh, the bar and drawing.
pub const STOCK_BUDGET: f64 = 0.008;
/// Steps of the first `sim.advance` call of a playback; then tuned to the time a call takes.
pub const FIRST_CHUNK: usize = 8;
/// The most steps of one call.
pub const MAX_CHUNK: usize = 4096;
/// The most `sim.advance` calls in one frame (a bound on the loop, whatever the clock says).
pub const MAX_CALLS: usize = 64;
/// Changes of the stock mesh remembered for the GPU, which rewrites the rows they name; one
/// further behind uploads the whole mesh.
pub const FIELD_EDITS: usize = 32;

/// Bytes of one stock vertex: position and normal (6 × f32), and 1.0 where the stock is cut
/// (below its top, or cut through inside the stock box), 0.0 where it is not.
pub const STOCK_VERTEX_BYTES: usize = 28;

/// Circle segments of the tool's outline.
const TOOL_SIDES: usize = 24;
/// The most rings of the tool's outline ([`tool_rings`]).
const TOOL_RINGS: usize = 3;
/// The most line vertices of the tool's outline: its rings and its half outline in four
/// planes through the axis ([`tool_lines`]).
pub const TOOL_VERTICES: usize =
    (TOOL_RINGS * TOOL_SIDES + 4 * (pathcraft_tool::outline::MAX_POINTS - 1)) * 2;

/// A file of the program, as `job.run` returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct SimFile {
    pub name: String,
    pub tool: Option<u32>,
}

/// A tool's size and shape for drawing it.
#[derive(Debug, Clone, PartialEq)]
pub struct SimTool {
    pub number: u32,
    pub diameter: f64,
    pub flute_length: f64,
    /// The cutter's half outline, `[ρ, h]` from the axis at the tip up (M2l.9): finite, ρ and
    /// h at least 0, at most `pathcraft_tool::outline::MAX_POINTS`; empty when `sim.stock` sent
    /// none (the tool is then drawn as a cylinder).
    pub profile: Vec<[f64; 2]>,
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
    /// One per segment: its move class (`MoveClass::id`, M2l.8), [`NO_MOVE`] for a jump; from
    /// the rapids and feeds of `classes` when `sim.stock` sends none.
    pub moves: Vec<u8>,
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
    /// A rotary setup (M6.17): how the part turns along the path; `None` on a table setup.
    pub turn: Option<PathTurn>,
}

/// How the part turns along the path (`sim.stock`'s `path.rotary`): the scene at point `i`
/// turns by `angles[i]` degrees about the line through `point` along `dir`.
#[derive(Debug, Clone, PartialEq)]
pub struct PathTurn {
    pub point: [f64; 3],
    /// Unit.
    pub dir: [f64; 3],
    /// One per point of the path, degrees.
    pub angles: Vec<f32>,
}

impl PathTurn {
    /// The `rotary` value at `p` of a path of `points` points, checked: a finite point, a unit
    /// direction and one finite angle per point.
    fn from_value(v: &Value, p: &str, points: usize) -> Result<PathTurn, String> {
        let triple = |key: &str| -> Result<[f64; 3], String> {
            let a = field(v, p, key)?
                .as_array()
                .filter(|a| a.len() == 3)
                .ok_or_else(|| format!("{p}/{key} is not three numbers"))?;
            let mut out = [0.0; 3];
            for (o, x) in out.iter_mut().zip(a) {
                *o = x
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("{p}/{key} is not three finite numbers"))?;
            }
            Ok(out)
        };
        let point = triple("axis_point")?;
        let dir = triple("axis_dir")?;
        let len = dir.iter().map(|x| x * x).sum::<f64>().sqrt();
        if (len - 1.0).abs() > 1e-6 {
            return Err(format!("{p}/axis_dir is not a unit vector"));
        }
        let key = format!("{p}/angles_f32");
        let bytes = base64::decode(text(v, p, "angles_f32")?).map_err(|e| format!("{key}: {e}"))?;
        if Some(bytes.len()) != points.checked_mul(4) {
            return Err(format!("{key}: {} bytes for {points} points", bytes.len()));
        }
        let angles = floats(&bytes, &key)?;
        Ok(PathTurn { point, dir, angles })
    }

    /// The scene's turn at point `i` and the next, `u` (0…1) of the way between them.
    pub fn at(&self, i: usize, u: f64) -> Option<super::camera::SceneTurn> {
        let a = f64::from(*self.angles.get(i)?);
        let b = self.angles.get(i + 1).map_or(a, |&b| f64::from(b));
        let deg = a + (b - a) * u.clamp(0.0, 1.0);
        Some(super::camera::SceneTurn::about(self.point, self.dir, deg))
    }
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
    /// The thread region's stock (D92) at `at` ([`tridexel`]); `None` without one.
    pub region: Option<Arc<RegionColumns>>,
    /// The region whose mesh is drawn: the grid leaves out the squares over its cells, and
    /// only its (a region without a mesh, being built or past the cap, shows the grid there).
    pub drawn: Option<Arc<RegionColumns>>,
}

/// The thread region of a `region` value at `path` (`sim.stock`'s and `sim.advance`'s): its
/// columns, read back with the engine's checks; anything else is an error.
fn region_of(r: &Value, path: &str) -> Result<Arc<RegionColumns>, String> {
    let cell = finite(r, path, "cell_mm")?;
    let key = format!("{path}/columns_i32");
    let bytes = base64::decode(text(r, path, "columns_i32")?).map_err(|e| format!("{key}: {e}"))?;
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(format!("{key}: a number is cut short"));
    }
    let cols: Vec<i32> = words.iter().map(|w| i32::from_le_bytes(*w)).collect();
    let key = format!("{path}/intervals_f32");
    let bytes =
        base64::decode(text(r, path, "intervals_f32")?).map_err(|e| format!("{key}: {e}"))?;
    let ivs = floats(&bytes, &key)?;
    let unsupported = r
        .get("unsupported")
        .and_then(Value::as_str)
        .map(str::to_owned);
    RegionColumns::from_flat(cell, &cols, &ivs, unsupported)
        .map(Arc::new)
        .map_err(|e| format!("{path}: {e}"))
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
        let region = s
            .get("region")
            .map(|r| region_of(r, "/stock/region"))
            .transpose()?;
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
            region,
            drawn: None,
        })
    }

    /// The cells of the grid around the region `r` (one more on each side): those whose squares
    /// it may hide.
    pub fn cells_around(&self, r: &RegionColumns) -> Option<CellBox> {
        let [x0, y0, x1, y1] = tridexel::bounds(r)?;
        let at = |v: f64, o: f64, n: usize| -> usize {
            let k = ((v - o) / self.cell).floor() - 1.0;
            if k <= 0.0 { 0 } else { (k as usize).min(n) }
        };
        let (i0, j0) = (
            at(x0, self.origin[0], self.nx),
            at(y0, self.origin[1], self.ny),
        );
        let (i1, j1) = (
            at(x1, self.origin[0], self.nx)
                .saturating_add(3)
                .min(self.nx),
            at(y1, self.origin[1], self.ny)
                .saturating_add(3)
                .min(self.ny),
        );
        (i1 > i0 && j1 > j0).then_some(CellBox {
            i: i0,
            j: j0,
            nx: i1 - i0,
            ny: j1 - j0,
        })
    }

    /// Height of cell `(i, j)`; `None` outside the grid.
    pub fn height(&self, i: usize, j: usize) -> Option<f32> {
        if i >= self.nx || j >= self.ny {
            return None;
        }
        self.heights.get(j * self.nx + i).copied()
    }

    /// Writes `c` into the grid: its rectangle of heights, its step and its region (a whole
    /// grid's region, or none; a changed region). Returns the rectangle of cells written
    /// (`None` when none changed).
    pub fn apply(&mut self, c: &StockChange) -> Option<CellBox> {
        self.at = c.at;
        if c.full || c.region.is_some() {
            self.region = c.region.clone();
        }
        let r = c.rect;
        if r.nx == 0 || r.ny == 0 {
            return None;
        }
        for (row, src) in c.heights.chunks(r.nx).enumerate() {
            let start = (r.j + row).saturating_mul(self.nx).saturating_add(r.i);
            if let Some(dst) = self.heights.get_mut(start..start.saturating_add(r.nx)) {
                dst.copy_from_slice(src);
            }
        }
        Some(r)
    }
}

/// A rectangle of the stock's cells: columns `i..i + nx`, rows `j..j + ny`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellBox {
    pub i: usize,
    pub j: usize,
    pub nx: usize,
    pub ny: usize,
}

impl CellBox {
    /// The smallest rectangle holding both.
    pub fn union(self, o: CellBox) -> CellBox {
        let (i, j) = (self.i.min(o.i), self.j.min(o.j));
        let i1 = (self.i + self.nx).max(o.i + o.nx);
        let j1 = (self.j + self.ny).max(o.j + o.ny);
        CellBox {
            i,
            j,
            nx: i1 - i,
            ny: j1 - j,
        }
    }
}

/// What `sim.advance` returned: the oracle's stock after `at` steps as the rectangle of cells
/// that changed from the stock the view has, or the whole grid (`full`).
#[derive(Debug, Clone, PartialEq)]
pub struct StockChange {
    pub at: usize,
    pub full: bool,
    pub rect: CellBox,
    /// The rectangle's heights, row-major, each finite.
    pub heights: Vec<f32>,
    /// The thread region at `at`: with `full` the region (`None`: none); otherwise a region
    /// whose columns changed, `None` when the one shown still holds.
    pub region: Option<Arc<RegionColumns>>,
}

impl StockChange {
    /// The change of a `sim.advance` value for the stock `shown`: the grid must be the one
    /// shown, the rectangle inside it, its heights finite and as many as its cells. Anything else
    /// is an error, never a panic or a part of the change.
    pub fn from_value(v: &Value, shown: &StockField) -> Result<StockChange, String> {
        let at = count(v, "", "at")?;
        let full = field(v, "", "full")?
            .as_bool()
            .ok_or("/full is not a boolean")?;
        let g = field(v, "", "grid")?;
        let p = "/grid";
        let o = field(g, p, "origin")?
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or_else(|| format!("{p}/origin is not a point"))?;
        let same = count(g, p, "nx")? == shown.nx
            && count(g, p, "ny")? == shown.ny
            && count(g, p, "stride")? == shown.stride as usize
            && finite(g, p, "cell_mm")? == shown.cell
            && finite(g, p, "bottom")? == shown.bottom
            && finite(g, p, "top")? == shown.top
            && o.iter()
                .zip(shown.origin)
                .all(|(x, want)| x.as_f64() == Some(want));
        if !same {
            return Err(format!(
                "{p}: not the grid of the stock shown ({} × {} cells at stride {}); simulate again",
                shown.nx, shown.ny, shown.stride
            ));
        }
        let p = "/rect";
        let r = field(v, "", "rect")?;
        let rect = CellBox {
            i: count(r, p, "i")?,
            j: count(r, p, "j")?,
            nx: count(r, p, "nx")?,
            ny: count(r, p, "ny")?,
        };
        let fits = |a: usize, n: usize, max: usize| a.checked_add(n).is_some_and(|e| e <= max);
        if !(fits(rect.i, rect.nx, shown.nx) && fits(rect.j, rect.ny, shown.ny)) {
            return Err(format!(
                "{p}: {} × {} cells at ({}, {}) outside the {} × {} grid",
                rect.nx, rect.ny, rect.i, rect.j, shown.nx, shown.ny
            ));
        }
        if full && (rect.i, rect.j, rect.nx, rect.ny) != (0, 0, shown.nx, shown.ny) {
            return Err(format!("{p}: a whole grid that is not the grid"));
        }
        let key = "/heights_f32";
        let bytes =
            base64::decode(text(v, "", "heights_f32")?).map_err(|e| format!("{key}: {e}"))?;
        let n = rect.nx * rect.ny;
        if Some(bytes.len()) != n.checked_mul(4) {
            return Err(format!("{key}: {} bytes for {n} cells", bytes.len()));
        }
        Ok(StockChange {
            at,
            full,
            rect,
            heights: floats(&bytes, key)?,
            region: v
                .get("region")
                .map(|r| region_of(r, "/region"))
                .transpose()?,
        })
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
                profile: match t.get("profile") {
                    Some(o) => profile_of(o, &format!("{p}/profile"))?,
                    None => Vec::new(),
                },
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
        let moves =
            match path.get("moves_u8") {
                Some(m) => {
                    let key = format!("{p}/moves_u8");
                    let m = m
                        .as_str()
                        .ok_or_else(|| format!("{key} is not a string"))
                        .and_then(|t| base64::decode(t).map_err(|e| format!("{key}: {e}")))?;
                    if m.len() != n {
                        return Err(format!("{key}: {} move classes for {n} segments", m.len()));
                    }
                    if let Some((i, b)) = m.iter().enumerate().find(|&(_, &b)| {
                        b != NO_MOVE && !MoveClass::ALL.iter().any(|c| c.id() == b)
                    }) {
                        return Err(format!("{key}: segment {i} has the unknown move class {b}"));
                    }
                    m
                }
                None => classes
                    .iter()
                    .map(|&b| match b & !ARC_FLAG {
                        seg::RAPID => MoveClass::Rapid.id(),
                        seg::FEED => MoveClass::Cut.id(),
                        _ => NO_MOVE,
                    })
                    .collect(),
            };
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
        let turn = match path.get("rotary") {
            Some(r) => Some(PathTurn::from_value(r, &format!("{p}/rotary"), n + 1)?),
            None => None,
        };
        Ok(SimData {
            turn,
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
            moves,
            step_ends,
            step_files,
            step_lines,
            tool_changes,
        })
    }

    /// Segment `i`'s move class ([`SimData::moves`], or from its rapid or feed when there are
    /// none); `None` for a jump or past the path.
    pub fn move_of(&self, i: usize) -> Option<MoveClass> {
        let b = *self.classes.get(i)? & !ARC_FLAG;
        match (b, self.moves.get(i)) {
            (seg::RAPID | seg::FEED, Some(&m)) => MoveClass::from_byte(m),
            (seg::RAPID, None) => Some(MoveClass::Rapid),
            (seg::FEED, None) => Some(MoveClass::Cut),
            _ => None,
        }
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

    /// The scene's turn after the first `k` steps ([`PathTurn`]); `None` on a table setup.
    pub fn turn_at(&self, k: usize) -> Option<super::camera::SceneTurn> {
        self.turn.as_ref()?.at(self.segments_at(k), 0.0)
    }

    /// The scene's turn at machine time `t`, as [`SimData::pose_at_time`] places the tool.
    pub fn turn_at_time(&self, t: f64) -> Option<super::camera::SceneTurn> {
        let turn = self.turn.as_ref()?;
        let i = self.segments_by(t);
        let start = self.leave(i);
        let span = f64::from(self.seconds.get(i).copied().unwrap_or(0.0));
        if t <= start || span <= 0.0 || self.points.get(i + 1).is_none() {
            return turn.at(i, 0.0);
        }
        turn.at(i, (t - start) / span)
    }

    /// The tool loaded at step `k` (the one the next move cuts with).
    pub fn tool_at(&self, k: usize) -> Option<&SimTool> {
        let step = k.saturating_sub(1);
        let t = self
            .tool_changes
            .iter()
            .take_while(|&&(s, _)| s <= step)
            .last()
            .map(|&(_, t)| t)?;
        self.tools.iter().find(|x| x.number == t)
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

    /// The clock waits for the stock (M2e.2): past step `ready`, the last whose stock is
    /// there, it goes back to that step's end, so the tool is where the stock shown has it.
    /// Returns whether it waited.
    pub fn hold(&mut self, ready: usize) -> bool {
        if self.position <= ready {
            return false;
        }
        self.position = ready.min(self.steps());
        self.time = self.time_of(self.position);
        true
    }
}

/// A `sim.advance` call under way beside the frames ([`Playback::advancing`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Advancing {
    /// The stock's step it starts from, and the step it reaches at most.
    pub from: usize,
    pub to: usize,
    /// When it started, by the front end's work clock (s).
    pub since: f64,
}

/// What the bar says of the stock shown ([`Playback::stock_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockState {
    /// The oracle's stock after the step shown.
    Following,
    /// Another step's: getting the step's stock failed (the bar shows why).
    Behind,
}

/// The speed playback runs at when the stock cannot keep up (M2e.2): the clock waits for the
/// stock, so the machine time played per second is below the speed chosen, and the bar says by
/// how much (`10× (limited to 6×)`). It is measured over about [`Pace::WINDOW`] of frames, and
/// what the bar shows changes at most every [`Pace::STEADY`], so nothing in it comes and goes
/// from frame to frame (M2e.4).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pace {
    /// Means over the window of a frame's time, the machine time it played and whether the
    /// clock waited (0 or 1), s.
    wall: f64,
    machine: f64,
    held: f64,
    /// The speed shown as limited, when it is.
    shown: Option<f64>,
    /// When what is shown last changed (egui's clock), s.
    changed: Option<f64>,
}

impl Pace {
    /// The time the speed is measured over, s.
    pub const WINDOW: f64 = 1.0;
    /// The least time between changes of what the bar shows, s.
    pub const STEADY: f64 = 0.5;
    /// The share of frames over the window the clock must have waited for the speed to be
    /// limited.
    const WAITS: f64 = 0.2;

    /// A frame at `now` of `wall` seconds that played `machine` seconds of machine time at
    /// `speed`, waiting for the stock (`held`) or not.
    pub fn record(&mut self, now: f64, wall: f64, machine: f64, speed: f64, held: bool) {
        if !(wall.is_finite() && wall > 0.0 && machine.is_finite() && now.is_finite()) {
            return;
        }
        let a = (wall / Self::WINDOW).min(1.0);
        if self.wall == 0.0 {
            (self.wall, self.machine) = (wall, machine.max(0.0));
        } else {
            self.wall += (wall - self.wall) * a;
            self.machine += (machine.max(0.0) - self.machine) * a;
        }
        self.held += (f64::from(u8::from(held)) - self.held) * a;
        let rate = (self.machine / self.wall).min(speed);
        let want = (self.held > Self::WAITS && rate < speed).then(|| round_speed(rate));
        let steady = self.changed.is_none_or(|t| now - t >= Self::STEADY);
        if want != self.shown && steady {
            self.shown = want;
            self.changed = Some(now);
        }
    }

    /// The speed the stock limits playback to, as the bar shows it; `None` when it keeps up.
    pub fn limited(&self) -> Option<f64> {
        self.shown
    }

    /// Paused or stopped: nothing is limited.
    pub fn reset(&mut self) {
        *self = Pace::default();
    }
}

/// A measured speed as the bar shows it: whole numbers from 1×, one decimal below.
pub fn round_speed(x: f64) -> f64 {
    if x >= 1.0 {
        x.round()
    } else {
        (x.max(0.0) * 10.0).round() / 10.0
    }
}

/// The speed chosen and the one the stock limits it to: `10× (limited to 6×)`.
pub fn limited_text(speed: f64, limited: f64) -> String {
    format!("{} (limited to {})", speed_text(speed), speed_text(limited))
}

/// The playback's path as line data, relative to the scene's origin like
/// [`super::buffers::SceneBuffers`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackBuffers {
    /// The path's points as line vertices; vertex `i` carries the class of segment `i`.
    pub path: Vec<u8>,
    pub path_vertices: u32,
    /// Index pairs, one per segment in program order, so the first `k` segments are the
    /// first `2k` indices.
    pub path_indices: Vec<u8>,
}

/// The stock's top as a mesh ([`field_mesh`]), relative to the scene's origin: a vertex per
/// cell and two triangles per square of four cells, in fixed places, so a change of some cells
/// rewrites only the rows around them ([`update_field_mesh`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FieldMesh {
    pub nx: usize,
    pub ny: usize,
    /// [`STOCK_VERTEX_BYTES`] per cell, row-major (`j * nx + i`).
    pub vertices: Vec<u8>,
    /// Six `u32` indices per square, row-major (`j * (nx - 1) + i`); all six the same vertex
    /// (no triangle) where the square holds no material.
    pub indices: Vec<u8>,
    pub index_count: u32,
    /// Top and bottom of the stock relative to the origin (the colour ramp of cut stock).
    pub stock_z: [f32; 2],
    origin: [f64; 3],
    stock_box: Option<Bounds>,
}

/// Bytes of one square's indices.
const SQUARE_BYTES: usize = 24;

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
    let last = n.saturating_sub(1);
    // A jump is hidden; the last point carries the last segment's class.
    let class_at = |i: usize| data.move_of(i).map_or(CLASS_HIDDEN, sim_class);
    out.path = Vec::with_capacity(data.points.len().saturating_mul(LINE_VERTEX_BYTES));
    for (i, p) in data.points.iter().enumerate() {
        let class = class_at(i.min(last));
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
/// differences. Squares whose four corners hold no material (at the bottom) draw nothing, so
/// cut-through and outside cells show nothing; the edge of the material slopes down over one
/// cell. A vertex is marked cut where its cell is below the stock's top, or has no material
/// left inside `stock_box` (cut through); the stock's own sides stay uncut.
pub fn field_mesh(
    s: &StockField,
    origin: [f64; 3],
    stock_box: Option<Bounds>,
) -> Result<FieldMesh, String> {
    let n = s.nx.checked_mul(s.ny).ok_or("the grid is too large")?;
    u32::try_from(n).map_err(|_| "too many stock cells for 32-bit indices")?;
    let squares = s.nx.saturating_sub(1) * s.ny.saturating_sub(1);
    let index_count = squares
        .checked_mul(6)
        .and_then(|c| u32::try_from(c).ok())
        .ok_or("too many stock triangles")?;
    let mut m = FieldMesh {
        nx: s.nx,
        ny: s.ny,
        vertices: vec![0; n.saturating_mul(STOCK_VERTEX_BYTES)],
        indices: vec![0; squares.saturating_mul(SQUARE_BYTES)],
        index_count,
        stock_z: [(s.top - origin[2]) as f32, (s.bottom - origin[2]) as f32],
        origin,
        stock_box,
    };
    let all = CellBox {
        i: 0,
        j: 0,
        nx: s.nx,
        ny: s.ny,
    };
    update_field_mesh(&mut m, s, all)?;
    Ok(m)
}

/// Rewrites the vertices and squares of `m` that the cells of `changed` touch (their normals
/// reach one cell around them) from `s`, the stock whose grid `m` was made for. Returns the rows
/// of vertices rewritten; the squares rewritten are those between them.
pub fn update_field_mesh(
    m: &mut FieldMesh,
    s: &StockField,
    changed: CellBox,
) -> Result<Range<usize>, String> {
    if (m.nx, m.ny) != (s.nx, s.ny) || s.heights.len() != s.nx.saturating_mul(s.ny) {
        return Err(format!(
            "a {} × {} stock for a {} × {} mesh",
            s.nx, s.ny, m.nx, m.ny
        ));
    }
    if changed.nx == 0 || changed.ny == 0 || s.nx == 0 || s.ny == 0 {
        return Ok(0..0);
    }
    let cols = changed.i.saturating_sub(1)..changed.i.saturating_add(changed.nx + 1).min(s.nx);
    let rows = changed.j.saturating_sub(1)..changed.j.saturating_add(changed.ny + 1).min(s.ny);
    let bottom = s.bottom as f32;
    let top = s.top as f32;
    let h = |i: usize, j: usize| s.height(i, j).unwrap_or(bottom);
    let stock_box = m.stock_box;
    let origin = m.origin;
    let inside = |x: f64, y: f64| {
        stock_box.is_some_and(|b| {
            (b.min[0]..=b.max[0]).contains(&x) && (b.min[1]..=b.max[1]).contains(&y)
        })
    };
    for j in rows.clone() {
        for i in cols.clone() {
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
            let at = (j * s.nx + i) * STOCK_VERTEX_BYTES;
            let Some(dst) = m.vertices.get_mut(at..at + STOCK_VERTEX_BYTES) else {
                continue;
            };
            let values = [x - origin[0], y - origin[1], z - origin[2]]
                .into_iter()
                .chain(nrm)
                .chain([if cut { 1.0 } else { 0.0 }]);
            for (d, v) in dst.as_chunks_mut::<4>().0.iter_mut().zip(values) {
                d.copy_from_slice(&(v as f32).to_le_bytes());
            }
        }
    }
    let sx = s.nx - 1;
    for j in rows.start..rows.end.min(s.ny - 1) {
        for i in cols.start..cols.end.min(sx) {
            let a = (j * s.nx + i) as u32;
            let b = a + 1;
            let c = a + s.nx as u32;
            let d = c + 1;
            // The thread region's mesh stands in for the grid over its cells.
            let covered = s.drawn.as_deref().is_some_and(|r| {
                let x = s.origin[0] + (i as f64 + 0.5) * s.cell;
                let y = s.origin[1] + (j as f64 + 0.5) * s.cell;
                tridexel::covers(r, x, y)
            });
            let empty = covered
                || [h(i, j), h(i + 1, j), h(i, j + 1), h(i + 1, j + 1)]
                    .iter()
                    .all(|&z| z <= bottom);
            let square = if empty { [a; 6] } else { [a, b, d, a, d, c] };
            let at = (j * sx + i) * SQUARE_BYTES;
            let Some(dst) = m.indices.get_mut(at..at + SQUARE_BYTES) else {
                continue;
            };
            for (d, k) in dst.as_chunks_mut::<4>().0.iter_mut().zip(square) {
                d.copy_from_slice(&k.to_le_bytes());
            }
        }
    }
    Ok(rows)
}

impl FieldMesh {
    /// The bytes of the vertex rows `rows`, with their offset in [`FieldMesh::vertices`].
    pub fn vertex_rows(&self, rows: &Range<usize>) -> Option<(usize, &[u8])> {
        let row = self.nx.checked_mul(STOCK_VERTEX_BYTES)?;
        let (a, b) = (
            rows.start.checked_mul(row)?,
            rows.end.min(self.ny).checked_mul(row)?,
        );
        Some((a, self.vertices.get(a..b)?))
    }

    /// The bytes of the squares between the vertex rows `rows`, with their offset in
    /// [`FieldMesh::indices`].
    pub fn square_rows(&self, rows: &Range<usize>) -> Option<(usize, &[u8])> {
        let row = self.nx.saturating_sub(1).checked_mul(SQUARE_BYTES)?;
        let end = rows.end.min(self.ny.saturating_sub(1));
        let (a, b) = (
            rows.start.checked_mul(row)?,
            end.max(rows.start).checked_mul(row)?,
        );
        Some((a, self.indices.get(a..b)?))
    }
}

/// The stock mesh a frame draws: the mesh, the version of it, and the rows changed by each
/// recent version, so the GPU can rewrite only those rows of the copy it has.
#[derive(Debug, Clone)]
pub struct FieldFrame {
    pub mesh: Arc<FieldMesh>,
    /// Changes when the mesh is made anew (its size, the origin): the GPU uploads it whole.
    pub layout: u64,
    pub version: u64,
    /// `(version, vertex rows)` of the last changes, oldest first: the rows that version
    /// rewrote ([`FIELD_EDITS`] of them).
    pub edits: Vec<(u64, Range<usize>)>,
    /// The thread region's mesh and its version (a new version: upload it whole); `None`
    /// without a region.
    pub region: Option<(Arc<RegionDraw>, u64)>,
}

impl FieldFrame {
    /// The vertex rows to rewrite on a copy of version `had` of the same layout to make it this
    /// version: `Some(empty)` when it is this version, `None` when the edits do not reach back
    /// to it (upload it whole).
    pub fn rows_since(&self, had: u64) -> Option<Range<usize>> {
        if had == self.version {
            return Some(0..0);
        }
        if had > self.version {
            return None;
        }
        let first = self.edits.first()?.0;
        if first > had.saturating_add(1) {
            return None;
        }
        self.edits
            .iter()
            .filter(|(v, _)| *v > had)
            .map(|(_, r)| r.clone())
            .filter(|r| !r.is_empty())
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
            .or(Some(0..0))
    }
}

/// Whether two regions are the same one (the same columns shown).
fn same_region(a: &Option<Arc<RegionColumns>>, b: &Option<Arc<RegionColumns>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// A tool's half outline as `sim.stock` sends it (M2l.9): a list of `[ρ, h]` pairs, finite,
/// neither below 0, at most `pathcraft_tool::outline::MAX_POINTS`.
fn profile_of(v: &Value, p: &str) -> Result<Vec<[f64; 2]>, String> {
    let list = v.as_array().ok_or_else(|| format!("{p} is not a list"))?;
    if list.len() > pathcraft_tool::outline::MAX_POINTS {
        return Err(format!(
            "{p}: {} points, more than an outline has",
            list.len()
        ));
    }
    list.iter()
        .enumerate()
        .map(|(i, q)| {
            let pair = q
                .as_array()
                .and_then(|a| match a.as_slice() {
                    [r, h] => Some([r.as_f64()?, h.as_f64()?]),
                    _ => None,
                })
                .filter(|[r, h]| r.is_finite() && h.is_finite() && *r >= 0.0 && *h >= 0.0);
            pair.ok_or_else(|| format!("{p}/{i} is not a point [ρ, h] of a tool"))
        })
        .collect()
}

/// The half outline drawn for `tool`: its profile, or a cylinder of its diameter up to its
/// flute length (at least as high as it is wide) when it has none.
fn tool_outline(tool: &SimTool) -> Vec<[f64; 2]> {
    if tool.profile.len() >= 2 {
        return tool.profile.clone();
    }
    let r = tool.diameter / 2.0;
    let top = tool.flute_length.max(tool.diameter);
    vec![[0.0, 0.0], [r, 0.0], [r, top]]
}

/// The points of `outline` that get a ring, at most [`TOOL_RINGS`], by index: where the end
/// flat ends (a flat end mill's or a cone's tip flat, its last point at the tip's height with ρ
/// above 0), where the cutter first reaches its diameter, and the top.
pub fn tool_rings(outline: &[[f64; 2]]) -> Vec<usize> {
    let Some(&[_, h0]) = outline.first() else {
        return Vec::new();
    };
    let mut rings = Vec::with_capacity(TOOL_RINGS);
    if let Some(i) = outline.iter().rposition(|&[r, h]| h == h0 && r > 0.0) {
        rings.push(i);
    }
    let widest = outline.iter().map(|p| p[0]).fold(0.0, f64::max);
    if let Some(i) = outline.iter().position(|&[r, _]| r >= widest && r > 0.0) {
        rings.push(i);
    }
    rings.push(outline.len() - 1);
    rings.sort_unstable();
    rings.dedup();
    rings
}

/// The tool's outline at a pose (M2l.9): its half outline in four planes through the axis, a
/// silhouette for every cutter kind, and rings where its end flat ends, where it reaches its
/// diameter and at its top (rule 7: the axis is the pose's, never assumed +Z). Line vertices
/// relative to `origin`, at most [`TOOL_VERTICES`] of them.
pub fn tool_lines(pose: PathPoint, tool: &SimTool, origin: [f64; 3]) -> Vec<u8> {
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
    let at = |angle: f64, [r, h]: [f64; 2]| -> [f64; 3] {
        let (c, s) = (m::cos(angle), m::sin(angle));
        [0, 1, 2].map(|k| tip[k] + (u[k] * c + v[k] * s) * r + a[k] * h)
    };
    let mut outline = tool_outline(tool);
    outline.truncate(pathcraft_tool::outline::MAX_POINTS);
    let step = 2.0 * m::PI / TOOL_SIDES as f64;
    let mut out = Vec::with_capacity(TOOL_VERTICES * LINE_VERTEX_BYTES);
    for i in tool_rings(&outline) {
        let Some(&p) = outline.get(i) else {
            continue;
        };
        for k in 0..TOOL_SIDES {
            push_vertex(&mut out, at(k as f64 * step, p), CLASS_TOOL);
            push_vertex(&mut out, at((k + 1) as f64 * step, p), CLASS_TOOL);
        }
    }
    for i in 0..4 {
        let angle = i as f64 * m::PI / 2.0;
        for pair in outline.windows(2) {
            if let [p, q] = *pair {
                push_vertex(&mut out, at(angle, p), CLASS_TOOL);
                push_vertex(&mut out, at(angle, q), CLASS_TOOL);
            }
        }
    }
    out
}

/// A loaded playback: the program, the player, the stock shown and its buffers.
#[derive(Debug, Clone)]
pub struct Playback {
    pub data: SimData,
    pub player: Player,
    /// The stock shown: the oracle's after `stock.at` steps.
    pub stock: StockField,
    /// The path's buffers; their generation is `generation`.
    pub buffers: Arc<PlaybackBuffers>,
    /// The stock's mesh, its layout and version, and the rows recent versions changed.
    pub field: Arc<FieldMesh>,
    pub field_layout: u64,
    pub field_version: u64,
    pub field_edits: Vec<(u64, Range<usize>)>,
    /// Cells written into `stock` since the mesh was last brought up to date.
    pending: Option<CellBox>,
    /// The thread region's mesh ([`tridexel`]) and its version ([`tridexel::next_version`]);
    /// `region_stale` when the region shown changed since its mesh was asked for; the mesh
    /// being built; why there is no mesh (for the bar); the most triangles of a mesh.
    pub region: Option<Arc<RegionDraw>>,
    pub region_version: u64,
    region_stale: bool,
    region_job: Option<Arc<std::sync::Mutex<tridexel::RegionJob>>>,
    pub region_note: Option<String>,
    pub region_cap: usize,
    /// The scene origin the buffers are relative to.
    pub origin: [f64; 3],
    /// The scene's stock box (where a cell without material was cut through).
    pub stock_box: Option<Bounds>,
    pub generation: u64,
    /// The last stock that did not come, with its error.
    pub error: Option<String>,
    /// The step whose stock did not come: not asked for again from there.
    pub failed: Option<usize>,
    /// Steps per `sim.advance` call while playing, tuned to the time calls take.
    pub chunk: usize,
    /// A `sim.advance` call on the engine's thread beside the frames (M2l.11): it brings the
    /// stock from step `from` to step `to` at most. The clock moves on into its steps meanwhile,
    /// the tool and the path with it, and waits at `to`.
    pub advancing: Option<Advancing>,
    /// The speed the stock allows, for the bar.
    pub pace: Pace,
    /// The clock before this frame moved it, s; `None` when not playing.
    tick: Option<(f64, f64)>,
    pub show_field: bool,
    /// The steps split by operation, with the findings marked (M2b.22).
    pub timeline: Timeline,
    /// The bar's height as laid out last frame, points; 0 before the first.
    pub bar_height: f32,
}

impl Playback {
    /// The tool's pose: at the step shown's end when the clock is there (Back, Forward, a
    /// seek), else where the clock has it on its way ([`SimData::pose_at_time`]).
    pub fn tool_pose(&self) -> Option<PathPoint> {
        if self.player.at_step() {
            self.data.pose_at(self.player.position())
        } else {
            self.data.pose_at_time(self.player.time())
        }
    }

    /// The scene's turn (a rotary setup, M6.17): the part turned as it stands where
    /// [`Playback::tool_pose`] has the tool; `None` on a table setup.
    pub fn scene_turn(&self) -> Option<super::camera::SceneTurn> {
        if self.player.at_step() {
            self.data.turn_at(self.player.position())
        } else {
            self.data.turn_at_time(self.player.time())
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

    /// What the stock shown is to the step shown.
    pub fn stock_state(&self) -> StockState {
        if self.stock.at == self.player.position() {
            StockState::Following
        } else {
            StockState::Behind
        }
    }

    /// The steps of the stock to ask for (`from` the stock shown, `to` the step shown), when
    /// they differ and the step's stock has not failed.
    pub fn stock_wanted(&self) -> Option<(usize, usize)> {
        let k = self.player.position();
        (self.stock.at != k && self.failed != Some(k)).then_some((self.stock.at, k))
    }

    /// The stock mesh as a frame draws it.
    pub fn field_frame(&self) -> FieldFrame {
        FieldFrame {
            mesh: Arc::clone(&self.field),
            layout: self.field_layout,
            version: self.field_version,
            edits: self.field_edits.clone(),
            region: self
                .region
                .as_ref()
                .filter(|r| r.index_count > 0)
                .map(|r| (Arc::clone(r), self.region_version)),
        }
    }

    /// Takes a `sim.advance` result: its cells go into the stock shown (the mesh follows in
    /// [`Playback::flush_stock`]). A failure, or a result that does not decode, is shown and
    /// stops the playback at the step, never drawn in part. Returns the steps it ran.
    pub fn take_stock(&mut self, result: Result<Value, CommandError>) -> Result<usize, String> {
        let k = self.player.position();
        let change = result
            .map_err(|e| format!("{}: {}", e.code, e.message))
            .and_then(|v| {
                let value = v.get("value").ok_or("the result has no value")?;
                let steps = count(value, "", "steps")?;
                if steps != self.data.steps() {
                    return Err(format!(
                        "the program changed ({steps} steps, not {}); simulate it again",
                        self.data.steps()
                    ));
                }
                let c = StockChange::from_value(value, &self.stock)?;
                if c.at > steps {
                    return Err(format!("/at: step {} of {steps}", c.at));
                }
                Ok(c)
            });
        match change {
            Ok(c) => {
                let ran = c.at.abs_diff(self.stock.at);
                let before = self.stock.region.clone();
                let changed = self.stock.apply(&c);
                if !same_region(&before, &self.stock.region) {
                    self.region_stale = true;
                }
                if let Some(r) = changed {
                    self.pending = Some(self.pending.map_or(r, |p| p.union(r)));
                }
                self.error = None;
                self.failed = None;
                Ok(ran)
            }
            Err(e) => {
                self.failed = Some(k);
                self.player.pause();
                let e = format!("the stock at step {k} does not load: {e}");
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Brings the mesh up to the stock shown: rewrites the rows the cells written since touch,
    /// a new version for the GPU.
    pub fn flush_stock(&mut self) {
        self.poll_region(false);
        let Some(r) = self.pending.take() else {
            return;
        };
        let mesh = Arc::make_mut(&mut self.field);
        match update_field_mesh(mesh, &self.stock, r) {
            Ok(rows) => {
                self.field_version = self.field_version.wrapping_add(1);
                self.field_edits.push((self.field_version, rows));
                if self.field_edits.len() > FIELD_EDITS {
                    self.field_edits.remove(0);
                }
            }
            Err(e) => {
                self.error = Some(format!(
                    "the stock at step {} does not draw: {e}",
                    self.stock.at
                ));
            }
        }
    }

    /// Waits for the thread region's mesh being built, and brings the mesh up to the stock
    /// shown (tests, and a front end that must have it).
    pub fn finish_region(&mut self) {
        self.poll_region(true);
        if self.region_job.is_some() || self.region_stale {
            self.poll_region(true);
        }
        self.flush_stock();
    }

    /// Takes a finished mesh, and starts one for the region shown when it changed (module
    /// docs of [`tridexel`]): the mesh shown stays, with the grid left out over its own cells,
    /// until the new one comes; one is built at a time, the latest region wins. A stock without
    /// a region (a seek to before the thread) takes the mesh away at once, and a mesh still
    /// being built for it is not shown.
    fn poll_region(&mut self, block: bool) {
        if self.stock.region.is_none() && (self.region.is_some() || self.stock.drawn.is_some()) {
            self.region = None;
            self.set_drawn(None);
            self.region_version = tridexel::next_version();
            self.region_note = None;
        }
        if let Some(job) = self.region_job.clone() {
            let done = match job.lock() {
                Ok(mut j) => match j.poll(block) {
                    Some(r) => Some((Arc::clone(&j.region), r)),
                    None => return,
                },
                Err(_) => None,
            };
            self.region_job = None;
            match done {
                Some((built, result)) => {
                    // A mesh of an older region is still shown, with the grid left out over
                    // its own cells, while the next one is built: playing through a thread,
                    // the region changes faster than a mesh is built.
                    let current = self
                        .stock
                        .region
                        .as_ref()
                        .is_some_and(|r| Arc::ptr_eq(r, &built));
                    match result {
                        // The stock has no region any more: nothing to show.
                        _ if self.stock.region.is_none() => {
                            self.region = None;
                            self.set_drawn(None);
                            self.region_note = None;
                        }
                        Ok(d) if d.index_count > 0 => {
                            self.region = Some(Arc::new(d));
                            self.set_drawn(Some(built));
                            self.region_note = None;
                        }
                        Ok(d) => {
                            self.region = None;
                            self.set_drawn(None);
                            self.region_note = Some(d.note.unwrap_or_else(|| {
                                "the thread region has no faces to draw".to_owned()
                            }));
                        }
                        Err(e) => {
                            self.region = None;
                            self.set_drawn(None);
                            self.region_note = Some(e);
                        }
                    }
                    self.region_version = tridexel::next_version();
                    if !current {
                        self.region_stale = true;
                    }
                }
                None => {
                    self.region = None;
                    self.set_drawn(None);
                    self.region_version = tridexel::next_version();
                    self.region_note = Some("the thread region's mesh was lost".to_owned());
                }
            }
        }
        if self.region_job.is_some() || !std::mem::take(&mut self.region_stale) {
            return;
        }
        match self.stock.region.clone() {
            // The mesh shown stays until the new one comes (memory: the one shown and the one
            // being built).
            Some(r) => match tridexel::RegionJob::start(
                r,
                self.origin,
                self.stock.bottom,
                self.stock.top,
                self.region_cap,
            ) {
                Ok(j) => self.region_job = Some(Arc::new(std::sync::Mutex::new(j))),
                Err(e) => self.region_note = Some(e),
            },
            // No region (a whole stock before the thread): no mesh, the grid everywhere.
            None => {
                self.region = None;
                self.set_drawn(None);
                self.region_version = tridexel::next_version();
                self.region_note = None;
            }
        }
    }

    /// Whether a mesh of the thread region is being built (the bar says so).
    pub fn region_building(&self) -> bool {
        self.region_job.is_some()
    }

    /// Makes `d` the region the grid leaves out; the squares the old one and the new one cover
    /// are drawn anew.
    fn set_drawn(&mut self, d: Option<Arc<RegionColumns>>) {
        let old = std::mem::replace(&mut self.stock.drawn, d);
        for r in [old, self.stock.drawn.clone()].into_iter().flatten() {
            if let Some(b) = self.stock.cells_around(&r) {
                self.pending = Some(self.pending.map_or(b, |p| p.union(b)));
            }
        }
    }

    /// Tunes [`Playback::chunk`] to a call that ran `ran` steps in `seconds`: a call should
    /// take about a quarter of [`STOCK_BUDGET`], so the frame stops near it.
    pub fn tune_chunk(&mut self, ran: usize, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }
        if seconds > STOCK_BUDGET / 2.0 {
            self.chunk = (self.chunk / 2).max(1);
        } else if ran >= self.chunk && seconds < STOCK_BUDGET / 8.0 {
            self.chunk = self.chunk.saturating_mul(2).min(MAX_CHUNK);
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
        let mut buffers = PlaybackBuffers::default();
        build_path(&data, origin, &mut buffers)?;
        let field = field_mesh(&stock, origin, stock_box)?;
        let region_stale = stock.region.is_some();
        self.generation = self.generation.wrapping_add(1);
        let player = Player::timed(Arc::clone(&data.step_times), data.total, stock.at);
        let timeline = Timeline::build(&data, self.timeline_source.as_deref());
        self.playback = Some(Box::new(Playback {
            data,
            player,
            stock,
            buffers: Arc::new(buffers),
            field: Arc::new(field),
            field_layout: self.generation,
            field_version: 0,
            field_edits: Vec::new(),
            pending: None,
            region: None,
            region_version: tridexel::next_version(),
            region_stale,
            region_job: None,
            region_note: None,
            region_cap: pathcraft_engine::sim_region::MAX_REGION_TRIANGLES,
            origin,
            stock_box,
            generation: self.generation,
            error: None,
            failed: None,
            chunk: FIRST_CHUNK,
            advancing: None,
            pace: Pace::default(),
            tick: None,
            show_field: true,
            timeline,
            bar_height: 0.0,
        }));
        if let (Some(pick), Some(p)) = (self.pick.as_mut(), self.playback.as_deref()) {
            pick.set_playback(Some(&p.data));
        }
        Ok(())
    }

    /// Moves a playing clock on by the frame's time × the speed (the first part of a frame of
    /// playback; the shell then asks for the stock at the new step and calls
    /// [`View3d::playback_settle`]). Paused, nothing is limited. Returns whether it played.
    pub fn playback_tick(&mut self, now: f64, dt: f64) -> bool {
        self.now = now;
        let Some(p) = self.playback.as_deref_mut() else {
            return false;
        };
        if !p.player.playing() {
            p.tick = None;
            p.pace.reset();
            return false;
        }
        // A frame held up (by a slow call, a window move) does not jump playback ahead.
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        p.tick = Some((p.player.time(), dt));
        p.player.advance(dt);
        true
    }

    /// The end of a frame's playback: the stock's mesh follows the cells that came, and a clock
    /// past the stock waits for it ([`Player::hold`]); the speed played goes into [`Pace`].
    pub fn playback_settle(&mut self) {
        let now = self.now;
        let Some(p) = self.playback.as_deref_mut() else {
            return;
        };
        p.flush_stock();
        let Some((before, dt)) = p.tick.take() else {
            return;
        };
        // With a call under way the clock may run into the steps it brings (M2l.11).
        let ready = p.advancing.map_or(p.stock.at, |a| a.to.max(p.stock.at));
        let held = p.failed.is_none() && p.player.hold(ready);
        if held && !p.player.playing() {
            // The clock ran to the end this frame, the stock not yet: it plays on.
            p.player.play();
        }
        if p.player.playing() {
            let played = p.player.time() - before;
            p.pace.record(now, dt, played, p.player.speed(), held);
        } else {
            p.pace.reset();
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
        let mut buffers = PlaybackBuffers::default();
        let built = build_path(&p.data, origin, &mut buffers)
            .and_then(|()| field_mesh(&p.stock, origin, stock_box));
        match built {
            Ok(field) => {
                self.generation = self.generation.wrapping_add(1);
                p.buffers = Arc::new(buffers);
                p.field = Arc::new(field);
                p.field_layout = self.generation;
                p.field_edits.clear();
                p.pending = None;
                p.region_stale = true;
                p.origin = origin;
                p.stock_box = stock_box;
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
    /// end, the speed, the simulated stock, close), and the step and the stock shown. The clock
    /// moved before ([`View3d::playback_tick`]); a control that moves the step gets its stock
    /// from the shell after the view.
    pub(super) fn playback_bar(&mut self, ui: &mut Ui, canvas: egui::Rect) {
        use crate::icons::Icon;
        use crate::theme::ActionButton;
        let Some(p) = self.playback.as_deref_mut() else {
            return;
        };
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
        // One line: where playback is, which step the stock is for, the speed the stock limits
        // playing to, and the verdict on a failing program, cut at the bar's width with the
        // whole of it in its tooltip. It starts at the bar's left edge, and what may come and go
        // (the limited speed, at most every `Pace::STEADY`) comes after the text that stays, so
        // the text stays put (M2e.4).
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, rtl, |ui| {
            let mut parts = vec![(step_text(p, k), crate::theme::color::TEXT)];
            match p.stock_state() {
                StockState::Following => parts.push((
                    format!("Stock after step {}", p.stock.at),
                    crate::theme::color::LABEL,
                )),
                StockState::Behind => parts.push((
                    format!("Stock after step {} (not this step)", p.stock.at),
                    crate::theme::color::WARNING,
                )),
            }
            if let Some(limited) = p.pace.limited() {
                parts.push((
                    limited_text(p.player.speed(), limited),
                    crate::theme::color::WARNING,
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
            let whole = match p.pace.limited() {
                Some(_) => format!(
                    "{}\nThe stock simulation cannot keep up with this speed: the clock waits for it, so the tool and the stock stay in step",
                    job.text
                ),
                None => job.text.clone(),
            };
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(job).truncate())
                    .on_hover_text(whole);
            });
        });
        if let Some(e) = &p.error {
            ui.colored_label(ui.visuals().error_fg_color, e.clone());
        }
        if p.region_building() {
            ui.label("Building the thread region's mesh…");
        }
        // A thread region drawn as the grid: why (golden rule 2).
        if let Some(n) = &p.region_note {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("The thread region is shown as the grid: {n}"),
            );
        }
        let used = ui.min_rect().height() + 2.0 * margin.y;
        if (used - p.bar_height).abs() > 0.5 {
            p.bar_height = used;
            ui.ctx()
                .request_discard("the playback bar's height changed");
        }
        if close {
            self.clear_playback();
            return;
        }
        if p.player.playing() {
            ui.ctx().request_repaint();
        }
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
                field: None,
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
            field: Some(p.field_frame()),
            path_segments: u32::try_from(p.segments_shown()).unwrap_or(u32::MAX),
            show_field: p.show_field,
            tool,
            // A failing program's path and tool over the part, which hides a gouge (M2b.13).
            on_top: !p.data.pass,
        })
    }
}
