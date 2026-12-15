//! Playback on the oracle's resumable stock (M2e.2; architecture §9, `sim.advance`): the
//! stock of a [`Simulation`] after any step of its timeline, moved forward by the moves played
//! since the last call and never swept again from the program start, with the cells that
//! changed on the way.
//!
//! Source: the oracle's own simulation through its public API, `pathcraft_oracle::StockPlayer`
//! (docs/oracle.md §2 step 3, "Playback"): after `advance_to(p)` its stock is bit for bit
//! `stock_snapshots` at `p`, which is what `sim.stock` returns ([`crate::sim::stocks_after`]).
//! The engine simulates nothing itself. Going back is checkpointing a forward-only
//! computation: clones of the player (keyframes) taken while it advances, at steps that are
//! multiples of an interval; when there are more than the memory budget allows, every other one
//! goes and the interval doubles (the classic binary thinning of checkpoints), so the keyframes
//! stay spread over the steps played and their number within the cap.
//!
//! * Step `k` (0 to the step count) is [`crate::sim::snapshot_at`], except the last: after all
//!   steps the stock is the end of the last file, as `stocks_after` gives the oracle's final
//!   stock there.
//! * Memory: one player and at most [`Play::cap`] keyframes, each about one stock model
//!   ([`KEYFRAME_BYTES_PER_CELL`] bytes per oracle cell: a height and a blame tag), from a budget
//!   of [`KEYFRAME_BUDGET`] bytes and at most [`MAX_KEYFRAMES`]. On the 1.44 M cells of
//!   `corpus/17-hemisphere-r25` (0.05 mm) that is 11.5 MB a keyframe and 11 keyframes. A
//!   keyframe made inside a file the oracle reads only in part also holds the stock from before
//!   that file (`StockPlayer`'s one exception), so it can take twice that.
//! * What a call returns depends only on its steps (`from`, `to`) and the simulation, never on
//!   where the player happened to be: a player elsewhere first moves to `from` (from a
//!   keyframe) and forgets the changes on the way. So a front end can replay the last of many
//!   calls alone and get the same result (architecture §9.1, the Commands tab).
//! * A run that can have a thread region (M5.49, D92): a keyframe's player also carries the
//!   region's tiles and its move log. The oracle does not size them (issue #618 asks for
//!   `StockPlayer::memory_bytes`), so they are estimated generously ([`Play::region_cost`])
//!   and counted in the budget; the keyframes are thinned
//!   again after each region result. The oracle is asked for the region only where it can
//!   change: a whole result, a run of steps with a thread mill loaded, or, once there is a
//!   region, a run whose moves come within reach of it (any tool's moves are replayed into its
//!   tiles; the reach is the widest of every tool's cutter, shank and holder, plus 1 mm).
//! * A cancel (the command's token, which the oracle's player checks between the lines it
//!   runs) returns `cancelled`. The player may then have stopped between two steps, so it goes
//!   back to a fresh one at step 0; the keyframes, each taken at its step, stay. The next call
//!   returns what it would have returned without the cancelled one (the point above).

use crate::Cancel;
use crate::CommandError;
use crate::code;
use crate::sim::Simulation;
use crate::sim::snapshot_at;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RegionStock;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::CellRect;
use pathcraft_oracle::heightmap::Heightmap;
use std::sync::Arc;

/// The memory the keyframes of one playback may take, bytes (128 MiB): 11 keyframes of the
/// hemisphere's 1.44 M cells, more of a smaller grid.
pub const KEYFRAME_BUDGET: usize = 128 << 20;
/// The most keyframes, whatever the grid.
pub const MAX_KEYFRAMES: usize = 64;
/// Bytes a keyframe takes per oracle cell: an `f32` height and a `u32` blame tag.
pub const KEYFRAME_BYTES_PER_CELL: usize = 8;
/// Steps between keyframes at first; it doubles each time the keyframes are thinned.
pub const FIRST_INTERVAL: usize = 64;

/// What changed between the stock a call starts from and the one it ends at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The caller has no stock to change (no `from`, or `from` after `to`): the whole grid.
    Full,
    /// The smallest rectangle of oracle cells holding every cell that changed; `None`: none
    /// did.
    Cells(Option<CellRect>),
}

/// The resumable stock of one simulation (module docs).
#[derive(Clone)]
pub struct Play {
    files: Arc<[ProgramFile]>,
    input: Arc<VerifyInput>,
    /// Where step `k` is: `points[k]`, `k` from 0 to the step count.
    points: Vec<SnapshotAt>,
    /// The file and line of the last step.
    last: Option<SnapshotAt>,
    /// The player, after `at` steps.
    player: StockPlayer,
    at: usize,
    /// `(step, player there)`, steps rising, each a multiple of `interval`.
    keyframes: Vec<(usize, StockPlayer)>,
    interval: usize,
    cap: usize,
    /// Whether a run can have a thread region (`sim_region::may_have_region`): only then is
    /// the region followed.
    regions: bool,
    /// Per step (index `k` for step `k + 1`): whether a thread mill is loaded, whose moves may
    /// make or grow the region.
    mills: Vec<bool>,
    /// Per step: the extent `[x0, y0, x1, y1]` of its moves' tips in the workpiece frame. Once
    /// there is a region, every tool's moves are replayed into its tiles and may change its
    /// columns (a facing over a thread caps them), so a run of steps whose moves reach the
    /// region, grown by [`Play::reach`], is asked about whatever the tool.
    extents: Vec<[f64; 4]>,
    /// How far any tool of the input reaches from its axis, mm ([`tool_reach`]).
    reach: f64,
    /// The rectangle `[x0, y0, x1, y1]` the region's columns have covered (it only grows); `None`
    /// before there is one.
    region_box: Option<[f64; 4]>,
    /// Per step: the feed segments run once it has (the region's move log holds every feed
    /// move, M5.48), for a keyframe's cost.
    feeds: Vec<usize>,
    /// The step of the player's last region result, while the player is the one that made it
    /// (a keyframe or a restart forgets it): a call from there needs no new baseline.
    region_at: Option<usize>,
    /// The region's entries in the last result, as the oracle counts its snapshot memory
    /// (48 bytes a column, 16 an interval): the region tiles a keyframe's player carries.
    region_bytes: usize,
    /// The steps the last [`Play::serve`] ran from and to (`None` after a whole grid).
    span: Option<(usize, usize)>,
    /// Why the region could not be followed at the last baseline (its budget, a tile cap).
    region_failed: Option<String>,
}

/// What [`Play::region`] says of the thread region after a call.
#[derive(Debug, Clone, PartialEq)]
pub enum RegionNews {
    /// No column changed from the caller's region (or no run can have one).
    Unchanged,
    /// The region now (`None`: there is none).
    Region(Option<RegionStock>),
    /// The oracle could not give it (its snapshot budget, a cap): the stock still comes, the
    /// region is unsupported with this reason.
    Failed(String),
}

impl std::fmt::Debug for Play {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Play")
            .field("steps", &self.steps())
            .field("at", &self.at)
            .field("keyframes", &self.keyframe_steps())
            .field("interval", &self.interval)
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}

fn oracle_error(e: pathcraft_oracle::heightmap::Unsupported) -> CommandError {
    if e.code == code::CANCELLED {
        return crate::cancelled();
    }
    CommandError::new(
        code::INVALID_PARAMS,
        format!("the oracle's playback: {} ({})", e.message, e.code),
    )
}

impl Play {
    /// Playback of `sim` over the steps of its timeline `t`, at step 0.
    pub fn new(sim: &Simulation, t: &crate::sim::Timeline) -> Play {
        let steps = &t.steps;
        let files = Arc::clone(&sim.files);
        let input = Arc::clone(&sim.input);
        let n = steps.len();
        let mut points: Vec<SnapshotAt> = (0..n).map(|k| snapshot_at(steps, k)).collect();
        let last = (n > 0).then(|| snapshot_at(steps, n));
        // After the last step: the end of the last file, the oracle's final stock.
        points.push(match files.len().checked_sub(1) {
            Some(last) if n > 0 => SnapshotAt {
                file: last,
                line: usize::MAX,
            },
            _ => SnapshotAt { file: 0, line: 0 },
        });
        let player = StockPlayer::shared(Arc::clone(&files), Arc::clone(&input));
        let cells = player.stock().map_or(0, |s| s.grid.cells());
        Play {
            cap: keyframe_cap(cells),
            files,
            input,
            points,
            last,
            player,
            at: 0,
            keyframes: Vec::new(),
            interval: FIRST_INTERVAL,
            regions: crate::sim_region::may_have_region(&sim.input),
            mills: mill_steps(sim, t),
            extents: step_extents(t),
            reach: sim.input.tools.values().map(tool_reach).fold(0.0, f64::max),
            region_box: None,
            feeds: step_feeds(t),
            region_at: None,
            region_bytes: 0,
            span: None,
            region_failed: None,
        }
    }

    /// Whether the steps after the first `from` up to `to` may change the region: a thread
    /// mill is loaded at one of them, or, once there is a region, the moves of one reach it
    /// (grown by the largest tool radius).
    fn may_change_region(&self, from: usize, to: usize) -> bool {
        let span = from.min(to)..to.min(self.mills.len());
        if self
            .mills
            .get(span.clone())
            .is_some_and(|m| m.iter().any(|&b| b))
        {
            return true;
        }
        let Some(b) = self.region_box else {
            return false;
        };
        let r = self.reach;
        self.extents.get(span).is_some_and(|e| {
            e.iter().any(|x| {
                x[0] <= b[2] + r && x[2] >= b[0] - r && x[1] <= b[3] + r && x[3] >= b[1] - r
            })
        })
    }

    /// What a keyframe's player carries beside the grid, bytes, at step `k`: the region's
    /// tiles and its move log (module docs). The oracle states neither (an accessor is asked
    /// for in issue #618, `StockPlayer::memory_bytes`), so this is an estimate on the generous
    /// side: every 64 × 64 block of the region's cells a whole tile of 48-byte
    /// cells, 16 bytes an interval, 128 bytes a feed move logged.
    fn region_cost(&self, k: usize) -> usize {
        if !self.regions {
            return 0;
        }
        let log = self
            .feeds
            .get(k.min(self.feeds.len()).saturating_sub(1))
            .copied()
            .unwrap_or(0)
            .saturating_mul(128);
        self.region_bytes.saturating_add(log)
    }

    /// The player's region now, its changes since its last result taken; the memory a keyframe
    /// of it carries is noted for [`Play::keep`]. A failure other than a cancel is the
    /// region's, not the call's.
    fn take_region(
        &mut self,
        cancel: &Cancel,
    ) -> Result<Result<(Option<RegionStock>, bool), String>, CommandError> {
        match self.player.region(cancel) {
            Ok(r) => {
                let changed = self.player.take_changed_region().is_some();
                self.region_at = Some(self.at);
                if let Some(r) = &r {
                    let c = r.cell();
                    let mut tiles = std::collections::BTreeSet::new();
                    let mut b = self.region_box;
                    for ((i, j), _) in r.columns() {
                        tiles.insert((i.div_euclid(64), j.div_euclid(64)));
                        let (x0, y0) = (i as f64 * c, j as f64 * c);
                        let (x1, y1) = (x0 + c, y0 + c);
                        b = Some(b.map_or([x0, y0, x1, y1], |b| {
                            [b[0].min(x0), b[1].min(y0), b[2].max(x1), b[3].max(y1)]
                        }));
                    }
                    self.region_box = b;
                    let ivs = usize::try_from(r.intervals()).unwrap_or(usize::MAX);
                    self.region_bytes = tiles
                        .len()
                        .saturating_mul(64 * 64 * 48)
                        .saturating_add(ivs.saturating_mul(16))
                        .max(self.region_bytes);
                }
                // The keyframes kept so far carry what this player does: the budget again.
                self.thin();
                Ok(Ok((r, changed)))
            }
            Err(e) => {
                self.region_at = None;
                let e = oracle_error(e);
                if e.code == code::CANCELLED {
                    self.restart();
                    return Err(e);
                }
                Ok(Err(e.message))
            }
        }
    }

    /// The thread region's stock (M5.48, D92) after [`Play::at`] steps, as the last
    /// [`Play::serve`] left it: after a [`Change::Full`] the region (`None` inside: no region);
    /// after [`Change::Cells`] the region only when one of its columns changed between the
    /// call's `from` and where it stopped, else `None` (the caller's is still right). So it
    /// depends only on the steps, like the stock. Bit for bit `region_snapshots` at the
    /// player's position. `cancelled` once `cancel` is set (the player then restarts).
    ///
    /// The oracle is asked only where the answer can differ: for a whole grid, and for a run
    /// of steps with a thread mill loaded (a run without one changes no column); its baseline
    /// at `from` is the player's last result when the player made it there. A failure of the
    /// region alone (its budget, a cap) is [`RegionNews::Failed`], never the call's error.
    pub fn region(&mut self, change: &Change, cancel: &Cancel) -> Result<RegionNews, CommandError> {
        if !self.regions {
            return Ok(match change {
                Change::Full => RegionNews::Region(None),
                Change::Cells(_) => RegionNews::Unchanged,
            });
        }
        if let Some(why) = self.region_failed.take() {
            return Ok(RegionNews::Failed(why));
        }
        let full = matches!(change, Change::Full);
        if !full && !self.span.is_some_and(|(f, t)| self.may_change_region(f, t)) {
            return Ok(RegionNews::Unchanged);
        }
        Ok(match self.take_region(cancel)? {
            Ok((r, changed)) if full || changed => RegionNews::Region(r),
            Ok(_) => RegionNews::Unchanged,
            Err(why) => RegionNews::Failed(why),
        })
    }

    /// The steps of the timeline.
    pub fn steps(&self) -> usize {
        self.points.len().saturating_sub(1)
    }

    /// The file and line of step `k`'s last line (`None` for 0 and past the steps).
    pub fn point(&self, k: usize) -> Option<SnapshotAt> {
        match k {
            0 => None,
            k if k == self.steps() => self.last,
            k => self.points.get(k).copied(),
        }
    }

    /// The steps the stock is after.
    pub fn at(&self) -> usize {
        self.at
    }

    /// The stock after [`Play::at`] steps; `None` where the oracle has no stock model.
    pub fn stock(&self) -> Option<&Heightmap> {
        self.player.stock()
    }

    /// The most keyframes for this grid ([`keyframe_cap`]).
    pub fn cap(&self) -> usize {
        self.cap
    }

    /// The steps the keyframes are at.
    pub fn keyframe_steps(&self) -> Vec<usize> {
        self.keyframes.iter().map(|k| k.0).collect()
    }

    /// The keyframes' memory, bytes: [`KEYFRAME_BYTES_PER_CELL`] per oracle cell each, and
    /// the thread region's tiles the players carry (the last region's entries, as the oracle
    /// counts them).
    pub fn keyframe_bytes(&self) -> usize {
        let cells = self.stock().map_or(0, |s| s.grid.cells());
        let grid = cells.saturating_mul(KEYFRAME_BYTES_PER_CELL);
        self.keyframes
            .iter()
            .map(|kf| grid.saturating_add(self.region_cost(kf.0)))
            .fold(0usize, usize::saturating_add)
    }

    /// The stock after `to` steps, from the stock after `from` (module docs): forward from
    /// `from`, at most `max_steps` steps, with the cells that changed on the way; without
    /// `from`, or with `from` after `to`, the stock at `to` itself, from the nearest keyframe
    /// at or before it, and [`Change::Full`]. Returns the steps reached and the change;
    /// `cancelled` once `cancel` is set (module docs).
    pub fn serve(
        &mut self,
        from: Option<usize>,
        to: usize,
        max_steps: usize,
        cancel: &Cancel,
    ) -> Result<(usize, Change), CommandError> {
        let r = self.serve_checked(from, to, max_steps, cancel);
        if r.as_ref().is_err_and(|e| e.code == code::CANCELLED) {
            self.restart();
        }
        r
    }

    fn serve_checked(
        &mut self,
        from: Option<usize>,
        to: usize,
        max_steps: usize,
        cancel: &Cancel,
    ) -> Result<(usize, Change), CommandError> {
        let to = to.min(self.steps());
        match from {
            Some(f) if f <= to => {
                if self.at == f {
                    // Changes left from before `from` are not this call's.
                    self.player.take_changed();
                } else {
                    self.seek_checked(f, cancel)?;
                }
                let reached = to.min(f.saturating_add(max_steps));
                self.region_failed = None;
                if self.regions && self.may_change_region(f, reached) && self.region_at != Some(f) {
                    // The region at `from`, so the changes `region` reports start there.
                    if let Err(why) = self.take_region(cancel)? {
                        self.region_failed = Some(why);
                    }
                }
                let changed = self.advance(reached, cancel)?;
                self.span = Some((f, reached));
                Ok((reached, Change::Cells(changed)))
            }
            _ => {
                self.seek_checked(to, cancel)?;
                self.span = None;
                self.region_failed = None;
                Ok((to, Change::Full))
            }
        }
    }

    /// Moves to step `k`, forward from the player or from the nearest keyframe at or before
    /// `k`, whichever is later (a fresh player when there is neither); the changes on the way
    /// are forgotten. `cancelled` once `cancel` is set (module docs).
    pub fn seek(&mut self, k: usize, cancel: &Cancel) -> Result<(), CommandError> {
        let r = self.seek_checked(k, cancel);
        if r.as_ref().is_err_and(|e| e.code == code::CANCELLED) {
            self.restart();
        }
        r
    }

    /// A fresh player at step 0, after a cancel left this one between two steps.
    fn restart(&mut self) {
        self.player = StockPlayer::shared(Arc::clone(&self.files), Arc::clone(&self.input));
        self.at = 0;
        self.region_at = None;
    }

    fn seek_checked(&mut self, k: usize, cancel: &Cancel) -> Result<(), CommandError> {
        let k = k.min(self.steps());
        let i = self.keyframes.partition_point(|kf| kf.0 <= k);
        let key = i.checked_sub(1).and_then(|i| self.keyframes.get(i));
        let here = (self.at <= k).then_some(self.at);
        let use_key = key.filter(|kf| here.is_none_or(|h| kf.0 > h));
        match (use_key, here) {
            (Some((kk, p)), _) => {
                self.player = p.clone();
                self.at = *kk;
                self.region_at = None;
            }
            (None, Some(_)) => {}
            (None, None) => self.restart(),
        }
        self.advance(k, cancel)?;
        self.player.take_changed();
        Ok(())
    }

    /// Runs forward to step `k` (not before [`Play::at`]), taking keyframes at the multiples
    /// of the interval it passes; returns the cells changed since the last read.
    fn advance(&mut self, k: usize, cancel: &Cancel) -> Result<Option<CellRect>, CommandError> {
        let k = k.min(self.steps());
        while self.at < k {
            let next = (self.at / self.interval)
                .saturating_add(1)
                .saturating_mul(self.interval);
            let target = next.min(k);
            if !self.files.is_empty() {
                let p = *self.points.get(target).ok_or_else(|| {
                    CommandError::new(code::INVALID_PARAMS, format!("no step {target}"))
                })?;
                self.player
                    .advance_to_cancellable(p, cancel)
                    .map_err(oracle_error)?;
            }
            self.at = target;
            if target == next {
                self.keep(target);
            }
        }
        Ok(self.player.take_changed())
    }

    /// Keeps the player as the keyframe at step `k` unless there is one, then thins the
    /// keyframes to the cap.
    fn keep(&mut self, k: usize) {
        if self.cap == 0 || self.stock().is_none() {
            return;
        }
        let i = self.keyframes.partition_point(|kf| kf.0 < k);
        if self.keyframes.get(i).is_some_and(|kf| kf.0 == k) {
            return;
        }
        self.keyframes.insert(i, (k, self.player.clone()));
        self.thin();
    }

    /// Thins the keyframes (every other one goes, the interval doubles) until they fit the cap
    /// and the budget, a keyframe costing its grid and what its player carries of the region
    /// ([`Play::region_cost`]); after each region result too, which may raise that cost.
    fn thin(&mut self) {
        while self.keyframes.len() > self.cap || self.keyframe_bytes() > KEYFRAME_BUDGET {
            if self.keyframes.is_empty() {
                break;
            }
            match self.interval.checked_mul(2) {
                Some(next) => self.interval = next,
                None => {
                    self.keyframes.clear();
                    break;
                }
            }
            let every = self.interval;
            self.keyframes.retain(|kf| kf.0 % every == 0);
        }
    }
}

/// How far from its axis a tool can touch the stock, mm, on the generous side: the widest of
/// its cutter, its shank and its holder sections (the oracle sweeps shank and holder too), plus
/// 1 mm. A tool with a number that is not finite reaches everywhere.
fn tool_reach(t: &pathcraft_tool::Tool) -> f64 {
    let widest = t
        .holder
        .iter()
        .flat_map(|h| [h.d0, h.d1])
        .chain([t.effective_diameter(), t.shank_d])
        .fold(0.0, f64::max);
    if widest.is_finite() {
        widest / 2.0 + 1.0
    } else {
        f64::INFINITY
    }
}

/// Per step of `t`: the extent `[x0, y0, x1, y1]` of the tips of its segments (their start and
/// end points).
fn step_extents(t: &crate::sim::Timeline) -> Vec<[f64; 4]> {
    let mut out = Vec::with_capacity(t.steps.len());
    let mut first = 0usize;
    for s in &t.steps {
        let pts = t
            .points
            .get(first..=s.end.min(t.points.len().saturating_sub(1)));
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in pts.into_iter().flatten() {
            b = [
                b[0].min(p.p.x),
                b[1].min(p.p.y),
                b[2].max(p.p.x),
                b[3].max(p.p.y),
            ];
        }
        out.push(b);
        first = s.end;
    }
    out
}

/// Per step of `t`: the feed segments run once it has.
fn step_feeds(t: &crate::sim::Timeline) -> Vec<usize> {
    let mut n = 0usize;
    let mut first = 0usize;
    t.steps
        .iter()
        .map(|s| {
            let class = t
                .classes
                .get(first..s.end.min(t.classes.len()))
                .unwrap_or(&[]);
            n = n.saturating_add(
                class
                    .iter()
                    .filter(|&&c| c & 0x0f == crate::sim::seg::FEED)
                    .count(),
            );
            first = s.end;
            n
        })
        .collect()
}

/// Per step of `t`: whether the tool loaded is one the oracle judges as a thread mill
/// (`sim_region::is_mill`).
fn mill_steps(sim: &Simulation, t: &crate::sim::Timeline) -> Vec<bool> {
    let mut out = vec![false; t.steps.len()];
    for (i, &(first, tool)) in t.tools.iter().enumerate() {
        let end = t.tools.get(i + 1).map_or(out.len(), |n| n.0).min(out.len());
        let mill = sim
            .input
            .tools
            .get(&tool)
            .is_some_and(crate::sim_region::is_mill);
        if let Some(slots) = out.get_mut(first.min(end)..end) {
            slots.fill(mill);
        }
    }
    out
}

/// The most keyframes for a grid of `cells` oracle cells: as many as fit
/// [`KEYFRAME_BUDGET`], at most [`MAX_KEYFRAMES`] (none for a grid above the budget).
pub fn keyframe_cap(cells: usize) -> usize {
    let each = cells.saturating_mul(KEYFRAME_BYTES_PER_CELL).max(1);
    (KEYFRAME_BUDGET / each).min(MAX_KEYFRAMES)
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
