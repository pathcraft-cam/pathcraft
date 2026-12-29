//! `sim.stock`: simulation playback from the oracle's stock model (architecture §9, §9.1): the
//! oracle's stock after any step of a setup's program, and the program's path as the oracle
//! read it. It returns positions and heights, never G-code.

use crate::Command;
use crate::CommandDocs;
use crate::CommandError;
use crate::Ctx;
use crate::Diagnostic;
use crate::Example;
use crate::Expect;
use crate::Location;
use crate::Output;
use crate::Severity;
use crate::base64;
use crate::code;
use crate::load::JobSource;
use crate::load::load_job;
use crate::pipeline;
use crate::sim;
use pathcraft_oracle::heightmap::CellRect;
use pathcraft_oracle::heightmap::Heightmap;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::sync::Arc;

pub struct Stock;

/// Default most cells of the returned grid (1024 × 1024).
pub const DEFAULT_MAX_CELLS: usize = 1 << 20;
/// Default chord tolerance of arcs in the path, mm.
pub const DEFAULT_TOLERANCE: f64 = 0.01;
/// Default most segments of the path.
pub const DEFAULT_MAX_SEGMENTS: usize = 4_000_000;
/// The most stocks one call returns (`at` and `at_many` together), whatever the grid.
pub const MAX_STOCKS: usize = 256;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StockParams {
    /// Path of the job file. Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session.
    #[serde(default)]
    pub session: bool,
    /// The job itself.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// The stock after this many steps (0: the stock before the first move). Default: after
    /// the last step, the oracle's final stock.
    #[serde(default)]
    pub at: Option<usize>,
    /// More step counts (each 0 to the step count), whose stocks come in `stocks` in this
    /// order, from the same pass over the program as `at`. With
    /// `at` at most `max_stocks` stocks per call; more is an error, never a shorter list.
    #[serde(default)]
    pub at_many: Option<Vec<usize>>,
    /// Report every `stride × stride` block of the oracle's cells as one cell, the lowest of
    /// them (1 to 256). Default: the smallest stride that fits `max_cells`.
    #[serde(default)]
    pub stride: Option<u32>,
    /// Most cells to return (1 to 64 000 000); a grid with more at the given `stride` is an
    /// error. Default 1 048 576.
    #[serde(default)]
    pub max_cells: Option<usize>,
    /// Include the path and the steps (default true); a caller that has them asks for the stock
    /// alone.
    #[serde(default)]
    pub include_path: Option<bool>,
    /// Chord tolerance for arcs in the path, mm (0.0001 to 10). Default 0.01.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Most path segments (1 to 16 000 000); a longer path is an error, never cut short.
    /// Default 4 000 000.
    #[serde(default)]
    pub max_segments: Option<usize>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimFile {
    /// The name the oracle's report uses (`T1`, …), as in `job.run`'s files.
    pub name: String,
    /// The T number loaded for the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<u32>,
    /// Its first step and its number of steps.
    pub first_step: usize,
    pub steps: usize,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimTool {
    pub number: u32,
    /// Cutting diameter, mm (the measured one when set).
    pub diameter: f64,
    pub flute_length: f64,
    /// The cutter's half outline (M2l.9): `[ρ, h]` points, mm, ρ from the axis and h above
    /// the tip, from the axis at the tip up to the flute length (a thread mill's up to its neck
    /// top), as the tool's own shape functions give it (`pathcraft_tool::outline`, the tool
    /// drawing's outline); empty (`[]`) when the tool's values give no shape.
    pub profile: Vec<[f64; 2]>,
}

/// The playback's tool for `t` ([`SimTool`]).
fn sim_tool(t: &pathcraft_tool::Tool) -> SimTool {
    let cutter = t.effective_cutter();
    let top = cutter
        .thread_form()
        .map_or(t.flute_length, |f| f.neck_top());
    SimTool {
        number: t.number,
        diameter: t.effective_diameter(),
        flute_length: t.flute_length,
        profile: pathcraft_tool::outline::outline(&cutter, t.effective_diameter() / 2.0, top)
            .map(|o| o.points)
            .unwrap_or_default(),
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ToolFrom {
    /// The first step with this tool loaded.
    pub step: usize,
    pub tool: u32,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimPath {
    pub segments: usize,
    /// Base64 of little-endian `f32`, six per point: the tip x, y, z and the tool axis x, y, z
    /// in the workpiece frame. Point 0 is the program start; segment `i` runs from point `i` to
    /// point `i + 1`.
    pub points_f32: String,
    /// Base64, one byte per segment: 0 rapid, 1 feed, 2 a jump to the next file's start (not
    /// a move), plus 16 for a chord of an arc.
    pub classes_u8: String,
    /// Base64, one byte per segment (M2l.8): the move class of the program line that drew it,
    /// as the post's line map gives it and the preview numbers it (0 rapid, 1 cut, 2 plunge,
    /// 3 ramp, 4 lead-in, 5 lead-out, 6 link, 7 drill, 8 reorient); a feed on a line no
    /// operation's move wrote is a cut, a jump is 255.
    pub moves_u8: String,
    /// Base64 of little-endian `u32`, one per step: the number of segments once it has run.
    pub step_ends_u32: String,
    /// Base64 of little-endian `u32`, one per step: its file (index into `files`).
    pub step_files_u32: String,
    /// Base64 of little-endian `u32`, one per step: its line in that file (1-based).
    pub step_lines_u32: String,
    /// The tool loaded from each step on, in step order.
    pub tool_changes: Vec<ToolFrom>,
    /// The chord tolerance used, mm.
    pub tolerance: f64,
    /// Base64 of little-endian `f32`, one per segment: the seconds of machine time its motion
    /// takes (0 for a jump), so playback runs in real time; `timing` says by which model.
    pub seconds_f32: String,
    /// Where the tool rests (dwells), in program order.
    pub waits: Vec<SimWait>,
    pub timing: SimTiming,
    /// A setup that turns the part on a rotary axis (M6.17): the joint's angle at each point,
    /// to turn the scene by so that the part turns as the program turns it. Absent on a table
    /// setup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotary: Option<SimRotary>,
}

/// How the part turns during playback (`engine::sim_rotary`): at point `i` of the path, turn
/// the whole scene (part, stock, path and tool) by `angles_f32[i]` degrees about the line
/// through `axis_point` along `axis_dir` (right-hand rule): the tool then stands along +Z, as
/// on the machine. The angle is the joint's value up to whole turns, continuous along the path.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimRotary {
    /// The rotary joint that turns the part (its G-code letter).
    pub joint: String,
    /// A point of the joint's axis in the workpiece frame, mm.
    pub axis_point: [f64; 3],
    /// The axis's direction (unit).
    pub axis_dir: [f64; 3],
    /// Base64 of little-endian `f32`, one per point of the path: the joint's angle, degrees.
    pub angles_f32: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimWait {
    /// The tool rests after this many segments (0: at the program start).
    pub segments: usize,
    pub seconds: f64,
}

/// Where playback's times come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimingModel {
    /// The cycle-time estimate, as `job.run`'s `cycle_time` (each move's share of its
    /// acceleration-limited profile, each dwell).
    Estimate,
    /// No estimate (`reason`): each move's length over its programmed feed, rapids at
    /// `rapid_mm_min`, dwells as programmed.
    Feed,
}

/// Playback's clock: where its times come from and the program's machine time.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimTiming {
    pub model: TimingModel,
    /// The program's machine time: every segment's and every rest's seconds (tool changes and
    /// pauses are not timed), rounded to 0.001.
    pub total_s: f64,
    /// With `feed`: the rapid speed used, mm/min (the machine's `rapid_estimate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rapid_mm_min: Option<f64>,
    /// With `feed`: why there is no estimate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimGrid {
    pub nx: usize,
    pub ny: usize,
    /// Oracle cells per reported cell along each side.
    pub stride: u32,
    /// Spacing of the reported cells, mm.
    pub cell_mm: f64,
    /// The oracle's cell size, mm.
    pub oracle_cell_mm: f64,
    /// Centre of cell (0, 0) in the workpiece frame, mm; cell (i, j) is `i·cell_mm`,
    /// `j·cell_mm` from it.
    pub origin: [f64; 2],
    /// The stock box's bottom and top, mm.
    pub bottom: f64,
    pub top: f64,
    /// Base64 of little-endian `f32`, row-major (`j · nx + i`): the top of material, each in
    /// `[bottom, top]`; `bottom` where none is left (cut through, or outside the stock).
    pub heights_f32: String,
    /// Cells with material above the bottom.
    pub material_cells: usize,
    /// The thread region's stock (D92), where the oracle judged a thread mill's moves on its
    /// tri-dexel columns: draw it instead of the grid over its cells. Absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<SimRegion>,
}

/// The thread region's stock (D92, M5.48): its tri-dexel columns, each the material along Z
/// over one cell of the region's lattice, in the workpiece frame. Outside the region the stock
/// is the grid's; over the region's cells it is these columns. Draw them as the boundary of
/// their boxes (each interval of a column a box over its cell): `engine::sim_region`'s
/// `RegionColumns::from_flat` and `mesh` build that mesh, which a vertical line through a cell
/// meets exactly at the column's interval ends.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimRegion {
    /// The region's cell, mm: column `(i, j)` stands over `[i·cell_mm, (i+1)·cell_mm] ×
    /// [j·cell_mm, (j+1)·cell_mm]` of the workpiece frame. A rotary stock with more Z rays
    /// than `max_cells` comes thinned (M2l.11): each column then stands for `ray_stride ×
    /// ray_stride` rays and holds the material all of them hold.
    pub cell_mm: f64,
    /// Lattice cells per side of a column: 1, every ray, unless the region is thinned.
    pub ray_stride: u32,
    pub columns: usize,
    pub intervals: usize,
    /// Base64 of little-endian `i32`, three per column, rows (`j` rising) then `i` rising:
    /// `i`, `j` and the column's number of intervals.
    pub columns_i32: String,
    /// Base64 of little-endian `f32`, two per interval in the columns' order: its bottom and
    /// top, mm, rising within a column.
    pub intervals_f32: String,
    /// Why the oracle could not follow the region, or could not give it (its snapshot
    /// budget, a cap). It then has no columns: `cell_mm` 0, `columns` and `intervals` 0, and
    /// both data strings empty; the stock is the grid's there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

impl SimRegion {
    /// A region the oracle could not give (its snapshot budget, a cap): no columns, and why.
    /// The stock comes as before; only the region is missing.
    pub(crate) fn failed(why: String) -> SimRegion {
        SimRegion {
            cell_mm: 0.0,
            ray_stride: 1,
            columns: 0,
            intervals: 0,
            columns_i32: String::new(),
            intervals_f32: String::new(),
            unsupported: Some(why),
        }
    }

    /// [`SimRegion::of`], or the region as failed with its reason.
    pub(crate) fn of_or_failed(r: &pathcraft_oracle::RegionStock) -> SimRegion {
        SimRegion::of(r).unwrap_or_else(|e| SimRegion::failed(e.message))
    }

    pub(crate) fn of(r: &pathcraft_oracle::RegionStock) -> Result<SimRegion, CommandError> {
        SimRegion::columns(&crate::sim_region::RegionColumns::of(r))
    }

    /// The columns `c`, or the region as failed with its reason.
    pub(crate) fn of_columns(c: &crate::sim_region::RegionColumns) -> SimRegion {
        SimRegion::columns(c).unwrap_or_else(|e| SimRegion::failed(e.message))
    }

    fn columns(c: &crate::sim_region::RegionColumns) -> Result<SimRegion, CommandError> {
        let (cols, ivs) = c
            .to_flat()
            .map_err(|e| CommandError::new(code::INVALID_PARAMS, format!("the region: {e}")))?;
        let cb: Vec<u8> = cols.iter().flat_map(|v| v.to_le_bytes()).collect();
        let ib: Vec<u8> = ivs.iter().flat_map(|v| v.to_le_bytes()).collect();
        Ok(SimRegion {
            cell_mm: c.cell,
            ray_stride: 1,
            columns: c.columns.len(),
            intervals: c.intervals(),
            columns_i32: base64::encode(&cb),
            intervals_f32: base64::encode(&ib),
            unsupported: c.unsupported.clone(),
        })
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimStockAt {
    /// The stock is the oracle's after this many steps.
    pub at: usize,
    /// The file and line of the last step run (absent at step 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub stock: SimGrid,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimStock {
    pub setup: String,
    /// Whether the oracle passed the program (the stock is shown either way).
    pub pass: bool,
    pub files: Vec<SimFile>,
    pub tools: Vec<SimTool>,
    /// Steps of the timeline: lines with at least one move, over all files in order.
    pub steps: usize,
    /// The stock is the oracle's after this many steps.
    pub at: usize,
    /// The file and line of the last step run (absent at step 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub stock: SimGrid,
    /// The stocks after each step count of `at_many`, in its order (only with `at_many`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stocks: Option<Vec<SimStockAt>>,
    /// The most stocks one call can return for this grid at this stride (`at` and `at_many`
    /// together): the oracle's snapshots × cells within its cap, the returned cells within
    /// 64 000 000, and at most 256.
    pub max_stocks: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<SimPath>,
}

fn param_error(pointer: &str, message: String) -> CommandError {
    CommandError::new(code::INVALID_PARAMS, message).at(Location::Param {
        pointer: pointer.into(),
    })
}

fn u32_le(values: impl Iterator<Item = usize>) -> Result<Vec<u8>, CommandError> {
    let mut out = Vec::new();
    for v in values {
        let v = u32::try_from(v)
            .map_err(|_| CommandError::new(code::INVALID_PARAMS, "a count beyond 32 bits"))?;
        out.extend_from_slice(&v.to_le_bytes());
    }
    Ok(out)
}

/// The timing of a timed timeline; a note when it is length over feed.
fn timing(t: &sim::Timeline, diagnostics: &mut Vec<Diagnostic>) -> SimTiming {
    let total_s = (t.total_seconds() * 1000.0).round() / 1000.0;
    match &t.timing {
        Some(sim::Timing::Feed {
            rapid_mm_min,
            reason,
        }) => {
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                PLAYBACK_BY_FEED,
                format!(
                    "playback times are each move's length over its programmed feed, rapids at {rapid_mm_min} mm/min, because there is no cycle-time estimate: {reason}"
                ),
                None,
            ));
            SimTiming {
                model: TimingModel::Feed,
                total_s,
                rapid_mm_min: Some(*rapid_mm_min),
                reason: Some(reason.clone()),
            }
        }
        _ => SimTiming {
            model: TimingModel::Estimate,
            total_s,
            rapid_mm_min: None,
            reason: None,
        },
    }
}

/// The session's simulation of the job source's setup (its key), made when there is none: the
/// pipeline of `job.run` (nothing written), said in a note. The flag says whether it was made
/// here, so a cancel after it takes it out again ([`forget_if_cancelled`]).
fn simulation(
    ctx: &mut Ctx,
    source: JobSource,
    setup: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<((String, String), bool), CommandError> {
    let loaded = load_job(ctx, &source)?;
    let index = pipeline::setup_index(&loaded, setup)?;
    let setup_id = loaded
        .job
        .setups
        .get(index)
        .map(|s| s.id.clone())
        .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
    let key = (loaded.label(), setup_id.clone());
    let made = !ctx.session.simulations.contains_key(&key);
    if made {
        // A judged run of the same inputs (`sim.render_png` made one) is reused (M2e.11).
        let c = crate::reuse::checked(ctx, &loaded, Some(&setup_id))?;
        diagnostics.extend(c.generated.diagnostics.iter().cloned());
        let limits = crate::cycle_time::Limits::of_machine(pipeline::machine(ctx, &loaded)?);
        ctx.session
            .simulations
            .insert(key.clone(), c.simulation(limits));
        diagnostics.push(Diagnostic::new(
            Severity::Info,
            "simulated",
            format!(
                "no program of setup `{setup_id}` in this session yet: generated, posted and verified it (nothing written)"
            ),
            None,
        ));
    }
    Ok((key, made))
}

/// `e`, after taking the simulation `key` out of the session when this command `made` it and
/// `e` is `cancelled`: a cancelled command changes nothing in the session (architecture §9,
/// "Cancellation"). The judged run it came from stays in `engine::reuse`, since the oracle
/// finished it before the cancel.
fn forget_if_cancelled(
    ctx: &mut Ctx,
    key: &(String, String),
    made: bool,
    e: CommandError,
) -> CommandError {
    if made && e.code == code::CANCELLED {
        ctx.session.simulations.remove(key);
    }
    e
}

/// The note that playback runs by length over feed (no cycle-time estimate).
pub const PLAYBACK_BY_FEED: &str = "playback_by_feed";

/// `asked`'s stocks of a table setup (the oracle's heightmap, with a thread's region where it
/// has one) on the grid reduced to fit `max_cells`, and the most stocks a call may ask for;
/// `None` where the oracle could not model the stock.
fn table_stocks(
    sim: &sim::Simulation,
    timeline: &sim::Timeline,
    asked: &[usize],
    stride: Option<u32>,
    max_cells: usize,
    cancel: &crate::Cancel,
) -> Result<Option<(Vec<SimStockAt>, usize)>, CommandError> {
    // The grid depends only on the stock, the resolution and the tools, so the final
    // stock's is every snapshot's.
    // A laser setup plays on its uncut stock (M2l.10): the same at every step.
    let Some(final_stock) = sim.final_stock.as_ref().or(sim.blank.as_ref()) else {
        return Ok(None);
    };
    let final_grid = final_stock.grid;
    let stride = sim::pick_stride(final_grid.nx, final_grid.ny, stride, max_cells)?;
    let s = stride.max(1) as usize;
    let reported = final_grid
        .nx
        .div_ceil(s)
        .saturating_mul(final_grid.ny.div_ceil(s))
        .max(1);
    let oracle_cells = u64::try_from(final_grid.cells()).unwrap_or(u64::MAX).max(1);
    let max_stocks = usize::try_from(pathcraft_oracle::MAX_SNAPSHOT_CELLS / oracle_cells)
        .unwrap_or(usize::MAX)
        .min(sim::MAX_CELLS / reported)
        .clamp(1, MAX_STOCKS);
    if asked.len() > max_stocks {
        return Err(param_error(
            "/at_many",
            format!(
                "{} stocks asked; this grid ({} × {} oracle cells, {reported} returned at stride {stride}) allows {max_stocks} per call with `at`",
                asked.len(),
                final_grid.nx,
                final_grid.ny
            ),
        ));
    }
    let (stocks, regions) = match (&sim.final_stock, &sim.blank) {
        (None, Some(blank)) => (
            vec![Some(Heightmap::clone(blank)); asked.len()],
            vec![Ok(None); asked.len()],
        ),
        _ => (
            sim::stocks_after(sim, &timeline.steps, asked, cancel)?,
            sim::regions_after(sim, &timeline.steps, asked, cancel)?,
        ),
    };
    let mut grids = Vec::with_capacity(asked.len());
    for ((k, hm), region) in asked.iter().zip(stocks).zip(regions) {
        let Some(hm) = hm else {
            return Ok(None);
        };
        let g = sim::reduce(&hm, &sim.input.stock, stride)?;
        let region = match region {
            Ok(r) => r.as_ref().map(SimRegion::of_or_failed),
            Err(why) => Some(SimRegion::failed(why)),
        };
        grids.push(stock_at(timeline, *k, &g, region));
    }
    Ok(Some((grids, max_stocks)))
}

/// `asked`'s stocks of a rotary setup (M6.17, `engine::sim_rotary`): the oracle's tri-dexel
/// stock, its Z rays as `region` and their tops as the grid, reduced to fit `max_cells`, and
/// the most stocks a call may ask for; `None` where the oracle has no tri-dexel stock.
fn rotary_stocks(
    sim: &sim::Simulation,
    timeline: &sim::Timeline,
    asked: &[usize],
    stride: Option<u32>,
    max_cells: usize,
    cancel: &crate::Cancel,
) -> Result<Option<(Vec<SimStockAt>, usize)>, CommandError> {
    // The lattice is the stock's, the same at every step: the stock before the first move
    // (a fresh player, which runs nothing) sizes the call before the oracle's sweep.
    let start = pathcraft_oracle::StockPlayer::shared(
        std::sync::Arc::clone(&sim.files),
        std::sync::Arc::clone(&sim.input),
    );
    let Some(first) = start.tri_dexel() else {
        return Ok(None);
    };
    let g = first.grid;
    let stride = sim::pick_stride(g.nx, g.ny, stride, max_cells)?;
    let (rays, ray_stride) = rotary_rays(g, stride, max_cells)?;
    let s = stride.max(1) as usize;
    let reported = g.nx.div_ceil(s).saturating_mul(g.ny.div_ceil(s)).max(1);
    // The oracle's cap counts every ray and further interval of each snapshot; a cut that
    // splits rays adds intervals, which the oracle's own cap then refuses.
    let each = first.intervals().max(1);
    let max_stocks = usize::try_from(pathcraft_oracle::MAX_SNAPSHOT_CELLS / each)
        .unwrap_or(usize::MAX)
        .min(sim::MAX_CELLS / reported.saturating_add(rays).max(1))
        .clamp(1, MAX_STOCKS);
    if asked.len() > max_stocks {
        return Err(param_error(
            "/at_many",
            format!(
                "{} stocks asked; this tri-dexel stock ({} × {} Z rays, {each} rays and intervals, {reported} cells returned at stride {stride}) allows {max_stocks} per call with `at`",
                asked.len(),
                g.nx,
                g.ny
            ),
        ));
    }
    let tdx = crate::sim_rotary::tri_dexels_after(sim, &timeline.steps, asked, cancel)?;
    let mut grids = Vec::with_capacity(asked.len());
    for (k, t) in asked.iter().zip(&tdx) {
        let Some(t) = t else {
            return Ok(None);
        };
        let (grid, region) = rotary_grid(t, stride, ray_stride);
        grids.push(stock_at(timeline, *k, &grid, Some(region)));
    }
    Ok(Some((grids, max_stocks)))
}

/// How a rotary setup's tri-dexel lattice `g` goes out as `region` (M5.49's columns): every Z
/// ray (stride 1) while they fit `max_cells`, else thinned ([`crate::sim_rotary::thinned`]) by
/// the least stride from the grid's `stride` (at least 2) up to [`sim::MAX_STRIDE`] whose
/// columns fit it (M2l.11). Returns the columns at most and that stride; a lattice that fits
/// at no stride is an error at `/max_cells`, never a region cut short.
fn rotary_rays(
    g: pathcraft_oracle::heightmap::Grid,
    stride: u32,
    max_cells: usize,
) -> Result<(usize, u32), CommandError> {
    let rays = g.nx.saturating_mul(g.ny);
    if rays <= max_cells {
        return Ok((rays, 1));
    }
    for s in stride.max(2)..=sim::MAX_STRIDE {
        let n = crate::sim_rotary::thinned_count(g.i0, g.j0, g.nx, g.ny, s);
        if n <= max_cells {
            return Ok((n, s));
        }
    }
    Err(param_error(
        "/max_cells",
        format!(
            "the tri-dexel stock has {rays} Z rays ({} × {}), which do not fit max_cells {max_cells} even thinned by {}: raise max_cells",
            g.nx,
            g.ny,
            sim::MAX_STRIDE
        ),
    ))
}

/// The Z rays of tri-dexel stock `t`, thinned by `ray_stride`, as the region drawn in place of
/// the grid, or the region as failed with the reason it cannot be given.
fn rotary_region(t: &pathcraft_oracle::tridexel::TriDexel, ray_stride: u32) -> SimRegion {
    match crate::sim_rotary::columns(t) {
        Ok(c) => {
            let g = t.grid;
            let end = |k0: i64, n: usize| {
                i64::try_from(n)
                    .ok()
                    .and_then(|n| k0.checked_add(n))
                    .unwrap_or(i64::MAX)
            };
            let lattice = [g.i0, g.j0, end(g.i0, g.nx), end(g.j0, g.ny)];
            let mut r = SimRegion::of_columns(&crate::sim_rotary::thinned(&c, ray_stride, lattice));
            if r.unsupported.is_none() {
                r.ray_stride = ray_stride.max(1);
            }
            r
        }
        Err(why) => SimRegion::failed(why),
    }
}

/// A rotary setup's tri-dexel stock `t` as `sim.stock` and `sim.advance` give it: its Z rays'
/// tops reduced by `stride`, and its Z rays as the region drawn in their place.
pub(crate) fn rotary_grid(
    t: &pathcraft_oracle::tridexel::TriDexel,
    stride: u32,
    ray_stride: u32,
) -> (sim::StockGrid, SimRegion) {
    let tops = crate::sim_rotary::tops(t);
    let h = sim::Heights {
        grid: t.grid,
        src: &tops,
        bottom: t.bottom(),
        top: t.stock_top(),
    };
    let grid = sim::reduce_heights(&h, stride);
    (grid, rotary_region(t, ray_stride))
}

/// The stock after `k` steps of `timeline` as `sim.stock` returns it.
fn stock_at(
    timeline: &sim::Timeline,
    k: usize,
    g: &sim::StockGrid,
    region: Option<SimRegion>,
) -> SimStockAt {
    let heights: Vec<u8> = g.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    let last = k.checked_sub(1).and_then(|i| timeline.steps.get(i));
    SimStockAt {
        at: k,
        file: last.map(|s| s.file),
        line: last.map(|s| s.line),
        stock: SimGrid {
            nx: g.nx,
            ny: g.ny,
            stride: g.stride,
            cell_mm: g.cell,
            oracle_cell_mm: g.oracle_cell,
            origin: g.origin,
            bottom: g.bottom,
            top: g.top,
            heights_f32: base64::encode(&heights),
            material_cells: g.material_cells,
            region,
        },
    }
}

impl Command for Stock {
    const ID: &'static str = "sim.stock";
    type Params = StockParams;
    type Output = SimStock;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Simulation playback: the oracle's stock model of a setup after any step of its program, and the path as the oracle read it.".into(),
            body: "Uses the programs the last `job.run` of this session posted and the oracle \
                   judged for the job source (`path`, `session` or inline) and setup, passed or \
                   not; when there are none, it runs the pipeline of `job.run` first (generate, \
                   post, verify; nothing is written), or takes the run the session judged for the \
                   same inputs, and keeps the result. A step is a line with at least one move, \
                   over the files in order; `at: k` is the stock after the \
                   first k steps: the oracle's own final stock of the program cut off after that \
                   line, so playback shows what the oracle checked, never the preview. `at_many` \
                   asks for more stocks (in `stocks`) in the same pass: the oracle sweeps the \
                   program once, up to the furthest step asked, without its checks; at most \
                   `max_stocks` stocks per call. The grid is reduced by `stride` (each cell the \
                   lowest of the cells it covers) to fit `max_cells`; more cells than that are an \
                   error, never a cut-off grid. The path (`include_path`) is the program read \
                   with the dialect's profile and the oracle's forward kinematics, arcs as chords \
                   within `tolerance`, with each step's file and line so a G-code view can \
                   follow, and each segment's seconds of machine time (`seconds_f32`, `waits`) \
                   from the cycle-time estimate of `job.run`, or, where there is none, from \
                   length over feed (`timing` says which and why). Bulk arrays are base64 of \
                   little-endian numbers. No G-code is returned or written. Call it to see the \
                   stock at a finding's line (`at` is a step, not a line: `include_path` maps \
                   steps to lines); heights are in mm in the workpiece frame. A setup that \
                   turns the part on a rotary axis is judged on the oracle's tri-dexel stock, \
                   and that stock is what plays back: its Z rays come as `region` (each ray's \
                   material intervals over its cell, drawn as the mesh of a thread's region; \
                   with more rays than `max_cells`, blocks of `ray_stride` × `ray_stride` rays, \
                   each the material all of them hold) and the grid holds their tops; the path's `rotary` gives the joint's angle \
                   at each point, to turn the scene by so the part turns as the program turns \
                   it.\n\n\
                   Errors: `no_open_job` with `session: true` and no open job; `io` when a part \
                   file cannot be read; `invalid_params` for a parameter out of range \
                   (`stride`, `max_cells`, more than `max_stocks` stocks) or a grid larger than \
                   `max_cells`: raise `stride`."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "No job open in the session".into(),
                    params: serde_json::json!({ "session": true }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job() }),
                    expect: Expect::Error(code::IO.into()),
                },
                Example {
                    before: vec![],
                    title: "More stocks than one call returns".into(),
                    params: serde_json::json!({ "session": true, "at_many": vec![0; MAX_STOCKS] }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    before: vec![],
                    title: "A stride out of range".into(),
                    params: serde_json::json!({ "session": true, "stride": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: StockParams) -> Result<Output<SimStock>, CommandError> {
        let tol = p.tolerance.unwrap_or(DEFAULT_TOLERANCE);
        if !(1e-4..=10.0).contains(&tol) {
            return Err(param_error(
                "/tolerance",
                format!("tolerance {tol} mm is outside 0.0001 to 10"),
            ));
        }
        let max_segments = p.max_segments.unwrap_or(DEFAULT_MAX_SEGMENTS);
        if !(1..=crate::preview::MAX_SEGMENTS).contains(&max_segments) {
            return Err(param_error(
                "/max_segments",
                format!(
                    "max_segments {max_segments} is outside 1 to {}",
                    crate::preview::MAX_SEGMENTS
                ),
            ));
        }
        let max_cells = p.max_cells.unwrap_or(DEFAULT_MAX_CELLS);
        if !(1..=sim::MAX_CELLS).contains(&max_cells) {
            return Err(param_error(
                "/max_cells",
                format!("max_cells {max_cells} is outside 1 to {}", sim::MAX_CELLS),
            ));
        }
        let at_many = p.at_many.unwrap_or_default();
        if at_many.len() >= MAX_STOCKS {
            return Err(param_error(
                "/at_many",
                format!(
                    "{} more stocks asked; one call returns at most {MAX_STOCKS} with `at`",
                    at_many.len()
                ),
            ));
        }
        if let Some(s) = p.stride
            && !(1..=sim::MAX_STRIDE).contains(&s)
        {
            return Err(param_error(
                "/stride",
                format!("stride {s} is outside 1 to {}", sim::MAX_STRIDE),
            ));
        }
        let mut diagnostics = Vec::new();
        let (key, made) = simulation(
            ctx,
            JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
            p.setup.as_deref(),
            &mut diagnostics,
        )?;
        let sim = ctx
            .session
            .simulations
            .get(&key)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no simulation"))?;
        // A rotary setup plays back with its part turning, or not at all.
        let turn = crate::sim_rotary::check(&sim.input)?;
        let include_path = p.include_path.unwrap_or(true);
        let timeline = if include_path {
            sim::timed_timeline(sim, tol, max_segments)?
        } else {
            sim::timeline(sim, tol, max_segments)?
        };
        diagnostics.extend(timeline.diagnostics.iter().cloned());
        let steps = timeline.steps.len();
        let at = p.at.unwrap_or(steps);
        if at > steps {
            return Err(param_error(
                "/at",
                format!("at {at} is past the last step ({steps})"),
            ));
        }
        if let Some((i, k)) = at_many.iter().enumerate().find(|(_, k)| **k > steps) {
            return Err(param_error(
                &format!("/at_many/{i}"),
                format!("at_many[{i}] {k} is past the last step ({steps})"),
            ));
        }
        let no_model = || {
            let mut e = CommandError::new(
                crate::commands::render::NO_STOCK_MODEL,
                "the oracle could not model the stock, so there is nothing to play back",
            );
            e.diagnostics = diagnostics.clone();
            e
        };
        let asked: Vec<usize> = std::iter::once(at).chain(at_many.iter().copied()).collect();
        let cancel = ctx.cancel.clone();
        let stocks = if crate::sim_rotary::is_rotary(&sim.input) {
            rotary_stocks(sim, &timeline, &asked, p.stride, max_cells, &cancel)
        } else {
            table_stocks(sim, &timeline, &asked, p.stride, max_cells, &cancel)
        };
        let (grids, max_stocks) = match stocks {
            Ok(Some(s)) => s,
            Ok(None) => return Err(no_model()),
            Err(e) => return Err(forget_if_cancelled(ctx, &key, made, e)),
        };
        let mut grids = grids.into_iter();
        let first = grids
            .next()
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no stock"))?;
        let stocks = (!at_many.is_empty()).then(|| grids.collect());
        let files =
            sim.files
                .iter()
                .enumerate()
                .map(|(fi, f)| {
                    let mine: Vec<usize> = timeline
                        .steps
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.file == fi)
                        .map(|(i, _)| i)
                        .collect();
                    SimFile {
                        name: f.name.clone(),
                        tool: f.tool,
                        first_step: mine.first().copied().unwrap_or_else(|| {
                            timeline.steps.iter().filter(|s| s.file < fi).count()
                        }),
                        steps: mine.len(),
                    }
                })
                .collect();
        let tools = sim.input.tools.values().map(sim_tool).collect();
        let path = if include_path {
            let mut pts = Vec::with_capacity(timeline.points.len().saturating_mul(24));
            for q in &timeline.points {
                for v in [
                    q.p.x,
                    q.p.y,
                    q.p.z,
                    q.axis.get().x,
                    q.axis.get().y,
                    q.axis.get().z,
                ] {
                    pts.extend_from_slice(&(v as f32).to_le_bytes());
                }
            }
            Some(SimPath {
                segments: timeline.classes.len(),
                points_f32: base64::encode(&pts),
                classes_u8: base64::encode(&timeline.classes),
                moves_u8: base64::encode(&timeline.moves),
                step_ends_u32: base64::encode(&u32_le(timeline.steps.iter().map(|s| s.end))?),
                step_files_u32: base64::encode(&u32_le(timeline.steps.iter().map(|s| s.file))?),
                step_lines_u32: base64::encode(&u32_le(timeline.steps.iter().map(|s| s.line))?),
                tool_changes: timeline
                    .tools
                    .iter()
                    .map(|&(step, tool)| ToolFrom { step, tool })
                    .collect(),
                tolerance: tol,
                seconds_f32: base64::encode(
                    &timeline
                        .seconds
                        .iter()
                        .flat_map(|&s| (s as f32).to_le_bytes())
                        .collect::<Vec<u8>>(),
                ),
                waits: timeline
                    .waits
                    .iter()
                    .map(|&(segments, seconds)| SimWait { segments, seconds })
                    .collect(),
                timing: timing(&timeline, &mut diagnostics),
                rotary: turn.map(|turn| {
                    let angles: Vec<u8> = timeline
                        .angles
                        .iter()
                        .flat_map(|&a| (a as f32).to_le_bytes())
                        .collect();
                    SimRotary {
                        joint: turn.joint,
                        axis_point: [turn.point.x, turn.point.y, turn.point.z],
                        axis_dir: [turn.dir.x, turn.dir.y, turn.dir.z],
                        angles_f32: base64::encode(&angles),
                    }
                }),
            })
        } else {
            None
        };
        Ok(Output {
            value: SimStock {
                setup: sim.setup.clone(),
                pass: sim.pass,
                files,
                tools,
                steps,
                at: first.at,
                file: first.file,
                line: first.line,
                stock: first.stock,
                stocks,
                max_stocks,
                path,
            },
            diagnostics,
        })
    }
}

pub struct Advance;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdvanceParams {
    /// Path of the job file. Give this, `session` or `job`.
    #[serde(default)]
    pub path: Option<String>,
    /// True: the job open in the session.
    #[serde(default)]
    pub session: bool,
    /// The job itself.
    #[serde(default)]
    pub job: Option<serde_json::Value>,
    /// The setup id. Default: the job's only setup.
    #[serde(default)]
    pub setup: Option<String>,
    /// The stock after this many steps (0 to the step count).
    pub to: usize,
    /// The step count of the stock the caller has (0 to the step count). At or before `to`:
    /// only the cells changed from it come back, and at most `max_steps` steps are run. Absent,
    /// or after `to`: the whole grid at `to`.
    #[serde(default)]
    pub from: Option<usize>,
    /// Most steps to run past `from` in this call (at least 1); the result's `at` says where it
    /// got to. Default: as far as `to`.
    #[serde(default)]
    pub max_steps: Option<usize>,
    /// Report every `stride × stride` block of the oracle's cells as one cell, the lowest of
    /// them (1 to 256). Default: the smallest stride that fits `max_cells`.
    #[serde(default)]
    pub stride: Option<u32>,
    /// Most cells of the grid (1 to 64 000 000), as `sim.stock`. Default 1 048 576.
    #[serde(default)]
    pub max_cells: Option<usize>,
}

/// The grid of the stock, without its heights.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimGridShape {
    pub nx: usize,
    pub ny: usize,
    /// Oracle cells per reported cell along each side.
    pub stride: u32,
    /// Spacing of the reported cells, mm.
    pub cell_mm: f64,
    /// The oracle's cell size, mm.
    pub oracle_cell_mm: f64,
    /// Centre of cell (0, 0) in the workpiece frame, mm.
    pub origin: [f64; 2],
    /// The stock box's bottom and top, mm.
    pub bottom: f64,
    pub top: f64,
}

/// A rectangle of the reported cells: columns `i..i + nx`, rows `j..j + ny`.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct SimRect {
    pub i: usize,
    pub j: usize,
    pub nx: usize,
    pub ny: usize,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SimAdvance {
    pub setup: String,
    /// Steps of the timeline, as `sim.stock` counts them.
    pub steps: usize,
    /// The stock is the oracle's after this many steps: `to`, or fewer when `max_steps` ran out.
    pub at: usize,
    /// The file and line of the last step run (absent at step 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The rectangle is the whole grid (no `from`, or `from` after `to`).
    pub full: bool,
    pub grid: SimGridShape,
    /// The cells that changed from the stock after `from` steps (every cell outside it is
    /// unchanged; cells inside may be too); 0 × 0 when none did.
    pub rect: SimRect,
    /// Base64 of little-endian `f32`, the rectangle's heights row-major (`j · nx + i` within
    /// it), each in `[bottom, top]`; `bottom` where no material is left.
    pub heights_f32: String,
    /// The thread region's stock at `at` (D92), as `sim.stock` gives it. With `full` it is the
    /// region, and absent when there is none. Otherwise it comes only when a column of the
    /// region changed from the stock after `from`; absent, the caller's region still holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<SimRegion>,
}

impl Command for Advance {
    const ID: &'static str = "sim.advance";
    type Params = AdvanceParams;
    type Output = SimAdvance;

    fn docs() -> CommandDocs {
        CommandDocs {
            summary: "Simulation playback, step by step: the oracle's stock of a setup after `to` steps, as the cells changed from the stock after `from`.".into(),
            body: "The stock of `sim.stock`, bit for bit, on the same grid (`stride`, \
                   `max_cells`), for a player that moves on frame by frame. The session keeps \
                   the oracle's resumable stock simulation per playback: forward it runs only \
                   the moves between `from` and `to` (at most `max_steps` steps; `at` says where \
                   it got), and returns the rectangle of cells that changed with their heights. \
                   Without `from`, or with `from` after `to`, it returns the whole grid at `to`, \
                   from the nearest of the keyframes it keeps while it advances (a memory budget \
                   of 128 MiB). The result depends only on the parameters, never on earlier \
                   calls, which only make it faster. Uses the program of the last `job.run` of \
                   the session for the job source and setup, or runs that pipeline first, as \
                   `sim.stock`. No G-code is returned or written. Call it from a player that \
                   steps through a program; for one stock, `sim.stock` is simpler. On a setup \
                   that turns the part on a rotary axis the stock is the oracle's tri-dexel \
                   one, as `sim.stock` gives it: the changed cells of the grid of its Z rays' \
                   tops, and its Z rays (thinned as `sim.stock`'s) as `region` whenever one changed.\n\n\
                   Errors: `no_open_job` with `session: true` and no open job; `io` when a part \
                   file cannot be read; `invalid_params` for a parameter out of range \
                   (`max_steps` of 0, `stride`, `max_cells`)."
                .into(),
            read_only: true,
            examples: vec![
                Example {
                    before: vec![],
                    title: "No job open in the session".into(),
                    params: serde_json::json!({ "session": true, "to": 0 }),
                    expect: Expect::Error(code::NO_OPEN_JOB.into()),
                },
                Example {
                    before: vec![],
                    title: "No steps to run".into(),
                    params: serde_json::json!({ "session": true, "to": 3, "from": 0, "max_steps": 0 }),
                    expect: Expect::Error(code::INVALID_PARAMS.into()),
                },
                Example {
                    before: vec![],
                    title: "A job whose part file is missing".into(),
                    params: serde_json::json!({ "job": crate::commands::job::example_job(), "to": 0 }),
                    expect: Expect::Error(code::IO.into()),
                },
            ],
        }
    }

    fn run(ctx: &mut Ctx, p: AdvanceParams) -> Result<Output<SimAdvance>, CommandError> {
        let max_cells = p.max_cells.unwrap_or(DEFAULT_MAX_CELLS);
        if !(1..=sim::MAX_CELLS).contains(&max_cells) {
            return Err(param_error(
                "/max_cells",
                format!("max_cells {max_cells} is outside 1 to {}", sim::MAX_CELLS),
            ));
        }
        if let Some(s) = p.stride
            && !(1..=sim::MAX_STRIDE).contains(&s)
        {
            return Err(param_error(
                "/stride",
                format!("stride {s} is outside 1 to {}", sim::MAX_STRIDE),
            ));
        }
        if p.max_steps == Some(0) {
            return Err(param_error(
                "/max_steps",
                "max_steps 0 runs no step; give at least 1".to_owned(),
            ));
        }
        let mut diagnostics = Vec::new();
        let (key, made) = simulation(
            ctx,
            JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
            p.setup.as_deref(),
            &mut diagnostics,
        )?;
        let cancel = ctx.cancel.clone();
        let sim = ctx
            .session
            .simulations
            .get_mut(&key)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no simulation"))?;
        let no_model = |diagnostics: &[Diagnostic]| {
            let mut e = CommandError::new(
                crate::commands::render::NO_STOCK_MODEL,
                "the oracle could not model the stock, so there is nothing to play back",
            );
            e.diagnostics = diagnostics.to_vec();
            e
        };
        // A rotary setup's stock is the oracle's tri-dexel one (M6.17), whose lattice the
        // player gives; a table setup's grid is its final stock's.
        let rotary = crate::sim_rotary::check(&sim.input)?.is_some();
        let table_grid = sim
            .final_stock
            .as_ref()
            .or(sim.blank.as_ref())
            .map(|s| s.grid);
        if !rotary && table_grid.is_none() {
            return Err(no_model(&diagnostics));
        }
        // A laser setup's stock is its uncut stock at every step (M2l.10): nothing to run.
        if let (None, Some(blank)) = (&sim.final_stock, &sim.blank) {
            let blank = Arc::clone(blank);
            let t = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS)?;
            let steps = t.steps.len();
            if p.to > steps {
                return Err(param_error(
                    "/to",
                    format!("to {} is past the last step ({steps})", p.to),
                ));
            }
            if let Some(f) = p.from
                && f > steps
            {
                return Err(param_error(
                    "/from",
                    format!("from {f} is past the last step ({steps})"),
                ));
            }
            let stride = sim::pick_stride(blank.grid.nx, blank.grid.ny, p.stride, max_cells)?;
            let change = match p.from {
                Some(f) if f <= p.to => crate::play::Change::Cells(None),
                _ => crate::play::Change::Full,
            };
            let point =
                p.to.checked_sub(1)
                    .and_then(|k| t.steps.get(k))
                    .map(|s| (s.file, s.line));
            let value = table_advance(&blank, &sim.input.stock, &change, stride)?;
            return Ok(Output {
                value: SimAdvance {
                    setup: sim.setup.clone(),
                    steps,
                    at: p.to,
                    file: point.map(|p| p.0),
                    line: point.map(|p| p.1),
                    ..value
                },
                diagnostics,
            });
        }
        if sim.play.is_none() {
            // The steps do not depend on the chord tolerance (a step is a line with a move), so
            // the coarsest makes the fewest segments.
            let t = sim::timeline(sim, 10.0, crate::preview::MAX_SEGMENTS)?;
            sim.play = Some(Box::new(crate::play::Play::new(sim, &t, &cancel)?));
        }
        let setup = sim.setup.clone();
        let shape = sim.input.stock;
        let play = sim
            .play
            .as_deref_mut()
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no playback"))?;
        let lattice = match table_grid {
            Some(g) if !rotary => Some(g),
            _ => play.tri_dexel().map(|t| t.grid),
        };
        let Some(lattice) = lattice else {
            return Err(no_model(&diagnostics));
        };
        let stride = sim::pick_stride(lattice.nx, lattice.ny, p.stride, max_cells)?;
        let ray_stride = if rotary {
            rotary_rays(lattice, stride, max_cells)?.1
        } else {
            1
        };
        let steps = play.steps();
        if p.to > steps {
            return Err(param_error(
                "/to",
                format!("to {} is past the last step ({steps})", p.to),
            ));
        }
        if let Some(f) = p.from
            && f > steps
        {
            return Err(param_error(
                "/from",
                format!("from {f} is past the last step ({steps})"),
            ));
        }
        let served = play.serve(p.from, p.to, p.max_steps.unwrap_or(usize::MAX), &cancel);
        let (at, change) = match served {
            Ok(s) => s,
            Err(e) => return Err(forget_if_cancelled(ctx, &key, made, e)),
        };
        let region = match play.region(&change, &cancel) {
            Ok(crate::play::RegionNews::Unchanged | crate::play::RegionNews::Region(None)) => None,
            Ok(crate::play::RegionNews::Region(Some(r))) => Some(SimRegion::of_or_failed(&r)),
            Ok(crate::play::RegionNews::Failed(why)) => Some(SimRegion::failed(why)),
            Err(e) => return Err(forget_if_cancelled(ctx, &key, made, e)),
        };
        let play = ctx
            .session
            .simulations
            .get_mut(&key)
            .and_then(|s| s.play.as_deref_mut())
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no playback"))?;
        let point = play.point(at);
        if rotary {
            let t = play.tri_dexel().ok_or_else(|| no_model(&diagnostics))?;
            let value = rotary_advance(t, &change, play.tri_dexel_changed(), stride, ray_stride);
            return Ok(Output {
                value: SimAdvance {
                    setup,
                    steps,
                    at,
                    file: point.map(|p| p.file),
                    line: point.map(|p| p.line),
                    ..value
                },
                diagnostics,
            });
        }
        let hm = play.stock().ok_or_else(|| no_model(&diagnostics))?;
        let value = table_advance(hm, &shape, &change, stride)?;
        Ok(Output {
            value: SimAdvance {
                setup,
                steps,
                at,
                file: point.map(|p| p.file),
                line: point.map(|p| p.line),
                region,
                ..value
            },
            diagnostics,
        })
    }
}

/// `sim.advance`'s result on a table setup for heightmap `hm` after `change`, reduced by
/// `stride`: the whole grid, the changed cells or none. `setup`, `steps`, `at`, `file`, `line`
/// and `region` are the caller's to fill.
fn table_advance(
    hm: &Heightmap,
    shape: &pathcraft_oracle::StockShape,
    change: &crate::play::Change,
    stride: u32,
) -> Result<SimAdvance, CommandError> {
    let (full, rect) = match change {
        crate::play::Change::Full => (true, sim::reduced_rect(hm, stride, None)),
        crate::play::Change::Cells(None) => (
            false,
            sim::GridRect {
                i: 0,
                j: 0,
                nx: 0,
                ny: 0,
            },
        ),
        crate::play::Change::Cells(Some(r)) => (false, sim::reduced_rect(hm, stride, Some(*r))),
    };
    let heights = sim::reduce_rect(hm, shape, stride, rect)?;
    let (bottom, top) = match shape {
        pathcraft_oracle::StockShape::Box { min, max } => (min.z, max.z),
        pathcraft_oracle::StockShape::Cylinder { .. } => {
            return Err(CommandError::new(
                code::UNSUPPORTED_AXIS_MODE,
                "cylindrical stock has no height field (tri-dexel: roadmap M6)",
            ));
        }
    };
    let g = hm.grid;
    let s = stride.max(1) as usize;
    let half = (s as f64 - 1.0) / 2.0 * g.cell;
    let bytes: Vec<u8> = heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    Ok(SimAdvance {
        setup: String::new(),
        steps: 0,
        at: 0,
        file: None,
        line: None,
        full,
        grid: SimGridShape {
            nx: g.nx.div_ceil(s),
            ny: g.ny.div_ceil(s),
            stride: s as u32,
            cell_mm: g.cell * s as f64,
            oracle_cell_mm: g.cell,
            origin: [g.cx(0) + half, g.cy(0) + half],
            bottom,
            top,
        },
        rect: SimRect {
            i: rect.i,
            j: rect.j,
            nx: rect.nx,
            ny: rect.ny,
        },
        heights_f32: base64::encode(&bytes),
        region: None,
    })
}

/// `sim.advance`'s result on a rotary setup (M6.17) for tri-dexel stock `t` after `change`
/// (`changed` the box the rays that changed pass through): the whole grid of its Z rays' tops
/// and their columns as the region after a whole result; after a run of steps, the grid's cells
/// over the box and the whole region again when a ray changed, nothing when none did. The
/// step fields are the caller's to set.
fn rotary_advance(
    t: &pathcraft_oracle::tridexel::TriDexel,
    change: &crate::play::Change,
    changed: Option<(pathcraft_geom::Vec3, pathcraft_geom::Vec3)>,
    stride: u32,
    ray_stride: u32,
) -> SimAdvance {
    let g = t.grid;
    let s = stride.clamp(1, sim::MAX_STRIDE) as usize;
    let half = (s as f64 - 1.0) / 2.0 * g.cell;
    let none = sim::GridRect {
        i: 0,
        j: 0,
        nx: 0,
        ny: 0,
    };
    let (full, rect) = match (change, changed) {
        (crate::play::Change::Full, _) => (true, sim::reduced_rect_of(g, stride, None)),
        (crate::play::Change::Cells(_), None) => (false, none),
        (crate::play::Change::Cells(_), Some((lo, hi))) => {
            // The oracle cells whose centres the box covers, one more on each side for its
            // rounding.
            let (i0, i1) = g.i_range(lo.x - g.cell, hi.x + g.cell);
            let (j0, j1) = g.j_range(lo.y - g.cell, hi.y + g.cell);
            let r = (i1 > i0 && j1 > j0).then_some(CellRect { i0, j0, i1, j1 });
            match r {
                Some(r) => (false, sim::reduced_rect_of(g, stride, Some(r))),
                None => (false, none),
            }
        }
    };
    let tops = crate::sim_rotary::tops(t);
    let h = sim::Heights {
        grid: g,
        src: &tops,
        bottom: t.bottom(),
        top: t.stock_top(),
    };
    let heights = sim::reduce_rect_of(&h, stride, rect);
    let bytes: Vec<u8> = heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    let region = (full || changed.is_some()).then(|| rotary_region(t, ray_stride));
    SimAdvance {
        setup: String::new(),
        steps: 0,
        at: 0,
        file: None,
        line: None,
        full,
        grid: SimGridShape {
            nx: g.nx.div_ceil(s),
            ny: g.ny.div_ceil(s),
            stride: s as u32,
            cell_mm: g.cell * s as f64,
            oracle_cell_mm: g.cell,
            origin: [g.cx(0) + half, g.cy(0) + half],
            bottom: h.bottom,
            top: h.top,
        },
        rect: SimRect {
            i: rect.i,
            j: rect.j,
            nx: rect.nx,
            ny: rect.ny,
        },
        heights_f32: base64::encode(&bytes),
        region,
    }
}

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;
