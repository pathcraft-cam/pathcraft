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
use crate::sim::Simulation;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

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
    /// order, from the same pass over the program as `at` (playback prefetches with it). With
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
    /// Include the path and the steps (default true); a player that has them asks for the stock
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

/// The note that playback runs by length over feed (no cycle-time estimate).
pub const PLAYBACK_BY_FEED: &str = "playback_by_feed";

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
                   post, verify; nothing is written) and keeps the result. A step is a line with \
                   at least one move, over the files in order; `at: k` is the stock after the \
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
                   little-endian numbers. No G-code is returned or written."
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
        let loaded = load_job(
            ctx,
            &JobSource {
                path: p.path,
                job: p.job,
                session: p.session,
            },
        )?;
        let index = pipeline::setup_index(&loaded, p.setup.as_deref())?;
        let setup_id = loaded
            .job
            .setups
            .get(index)
            .map(|s| s.id.clone())
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no setup"))?;
        let key = (loaded.label(), setup_id.clone());
        let mut diagnostics = Vec::new();
        if !ctx.session.simulations.contains_key(&key) {
            let c = pipeline::check_setup(ctx, &loaded, Some(&setup_id))?;
            diagnostics.extend(c.generated.diagnostics);
            let (files, pass, final_stock) = c.judged.playback_parts();
            let limits = crate::cycle_time::Limits::of_machine(pipeline::machine(ctx, &loaded)?);
            ctx.session.simulations.insert(
                key.clone(),
                Simulation {
                    setup: setup_id.clone(),
                    files,
                    input: c.input,
                    pass,
                    final_stock,
                    limits,
                },
            );
            diagnostics.push(Diagnostic::new(
                Severity::Info,
                "simulated",
                format!(
                    "no program of setup `{setup_id}` in this session yet: generated, posted and verified it (nothing written)"
                ),
                None,
            ));
        }
        let sim = ctx
            .session
            .simulations
            .get(&key)
            .ok_or_else(|| CommandError::new(code::INVALID_PARAMS, "no simulation"))?;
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
        // The grid depends only on the stock, the resolution and the tools, so the final
        // stock's is every snapshot's.
        let final_grid = sim.final_stock.as_ref().ok_or_else(no_model)?.grid;
        let stride = sim::pick_stride(final_grid.nx, final_grid.ny, p.stride, max_cells)?;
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
        let asked: Vec<usize> = std::iter::once(at).chain(at_many.iter().copied()).collect();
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
        let mut grids = Vec::with_capacity(asked.len());
        for (k, hm) in asked
            .iter()
            .zip(sim::stocks_after(sim, &timeline.steps, &asked)?)
        {
            let hm = hm.ok_or_else(no_model)?;
            let g = sim::reduce(&hm, &sim.input.stock, stride)?;
            let heights: Vec<u8> = g.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
            let last = k.checked_sub(1).and_then(|i| timeline.steps.get(i));
            grids.push(SimStockAt {
                at: *k,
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
                },
            });
        }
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
        let tools = sim
            .input
            .tools
            .values()
            .map(|t| SimTool {
                number: t.number,
                diameter: t.effective_diameter(),
                flute_length: t.flute_length,
            })
            .collect();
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

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;
