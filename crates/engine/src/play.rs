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
//!   `StockPlayer::memory_bytes`), so they are estimated from the timeline before any region
//!   result ([`Play::region_cost`]: the tiles the thread mills' moves can add, the log's entries
//!   with an arc as the oracle's fine chords) and counted in the budget whenever a keyframe is
//!   kept. The oracle is asked for the region only where it can change: a whole result, a run
//!   of steps with a thread mill loaded, or a run whose tool can touch where the thread mills
//!   before it can have made the region (any tool's moves are replayed into its tiles; the
//!   reach is the widest of every tool's cutter, shank and holder, plus 1 mm, and an arc
//!   counts where it runs, not where its chords do). Both depend only on the timeline.
//! * A rotary setup (M6.17): the player's stock is the oracle's tri-dexel one
//!   (`StockPlayer::tri_dexel`), the stock it is judged on; a keyframe costs that stock's bytes
//!   as the oracle counts them (`TriDexel::memory_bytes`), and what changed is the box the
//!   changed rays pass through (`StockPlayer::take_changed_tri_dexel`), gathered over the
//!   moves of a call ([`Play::tri_dexel_changed`]).
//! * A cancel (the command's token, which the oracle's player checks between the lines it
//!   runs) returns `cancelled`. The player may then have stopped between two steps, so it goes
//!   back to a fresh one at step 0; the keyframes, each taken at its step, stay. The next call
//!   returns what it would have returned without the cancelled one (the point above).

use crate::Cancel;
use crate::CommandError;
use crate::code;
use crate::sim::Simulation;
use crate::sim::snapshot_at;
use pathcraft_geom::Vec3;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RegionStock;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::CellRect;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::tridexel::TriDexel;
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
    /// Per step (index `k` for step `k + 1`): the reach of the thread mill loaded
    /// ([`mill_reach`]), `None` without one. Only a thread mill's moves make or grow the region.
    mills: Vec<Option<f64>>,
    /// Per step: the rectangle `[x0, y0, x1, y1]` of the workpiece frame its tool can touch:
    /// its moves' tips, an arc's chord grown by how far the arc can stray from it, all grown by
    /// the widest reach of any tool of the input ([`tool_reach`]). Once there is a region, every
    /// tool's moves are replayed into its tiles and may change its columns (a facing over a
    /// thread caps them).
    extents: Vec<[f64; 4]>,
    /// Per step: the rectangle the region's columns can cover once it has run (`None` before
    /// the first thread-mill step): the thread-mill steps' feed moves up to it (an arc as its
    /// whole circle), each grown by its mill's pad and 1 mm, as the oracle adds the tiles a
    /// mill's move can reach. It depends only on the timeline, so a fresh player answers as a
    /// warmed one.
    mill_box: Vec<Option<[f64; 4]>>,
    /// Per step: the region tiles the thread mills have added once it has run, counted as the
    /// oracle adds them ([`TileCount`]); `usize::MAX` once the oracle would give the region up.
    tiles: Vec<usize>,
    /// Per step: the tile references of the thread mills' moves once it has run ([`TileCount`]);
    /// `usize::MAX` as for [`Play::tiles`].
    refs: Vec<usize>,
    /// Per step: the entries of the region's move log once it has run (every feed move, an
    /// arc as the oracle's fine chords, M5.48), for a keyframe's cost.
    feeds: Vec<usize>,
    /// The step of the player's last region result, while the player is the one that made it
    /// (a keyframe or a restart forgets it): a call from there needs no new baseline.
    region_at: Option<usize>,
    /// The most intervals of a region result so far (16 bytes each in a keyframe's player).
    intervals: usize,
    /// The steps the last [`Play::serve`] ran from and to (`None` after a whole grid).
    span: Option<(usize, usize)>,
    /// Why the region could not be followed at the last baseline (its budget, a tile cap).
    region_failed: Option<String>,
    /// A rotary setup's tri-dexel stock (M6.17): a box every ray changed since the last read
    /// passes through (`StockPlayer::take_changed_tri_dexel`), gathered while it advances.
    tri_changed: Option<(Vec3, Vec3)>,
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
    /// Playback of `sim` over the steps of its timeline `t`, at step 0. `cancelled` once
    /// `cancel` is set (sizing the thread region's tiles takes a while on a long program).
    pub fn new(
        sim: &Simulation,
        t: &crate::sim::Timeline,
        cancel: &Cancel,
    ) -> Result<Play, CommandError> {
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
        let each = model_bytes(&player);
        let mills = mill_steps(sim, t);
        let reach = sim.input.tools.values().map(tool_reach).fold(0.0, f64::max);
        let g = step_geometry(t, &mills, reach, region_tile_mm(), cancel)?;
        Ok(Play {
            cap: keyframe_cap_bytes(each),
            files,
            input,
            points,
            last,
            player,
            at: 0,
            keyframes: Vec::new(),
            interval: FIRST_INTERVAL,
            regions: crate::sim_region::may_have_region(&sim.input),
            mills,
            extents: g.extents,
            mill_box: g.mill_box,
            tiles: g.tiles,
            refs: g.refs,
            feeds: step_feeds(t),
            region_at: None,
            intervals: 0,
            span: None,
            region_failed: None,
            tri_changed: None,
        })
    }

    /// Whether the steps after the first `from` up to `to` may change the region: a thread
    /// mill is loaded at one of them, or the tool of one can touch where the thread mills
    /// before it can have made the region ([`Play::mill_box`]). It depends only on the steps.
    fn may_change_region(&self, from: usize, to: usize) -> bool {
        (from.min(to)..to.min(self.mills.len())).any(|k| {
            if self.mills.get(k).is_some_and(Option::is_some) {
                return true;
            }
            let (Some(Some(b)), Some(x)) = (self.mill_box.get(k), self.extents.get(k)) else {
                return false;
            };
            // Written so that a NaN says "may change".
            !(x[0] > b[2] || x[2] < b[0] || x[1] > b[3] || x[3] < b[1])
        })
    }

    /// What a keyframe's player carries beside the grid, bytes, at step `k`: the region's
    /// tiles and its move log (module docs). The oracle states neither (an accessor is asked
    /// for in issue #618, `StockPlayer::memory_bytes`), so this is an estimate from the
    /// timeline, known before any region result: [`TILE_BYTES`] for every tile the thread
    /// mills have added, [`TILE_REF_BYTES`] for each of their moves' tile references, 16 bytes
    /// for each interval of the largest region seen, and [`LOG_ENTRY_BYTES`] for every entry of
    /// the move log.
    fn region_cost(&self, k: usize) -> usize {
        if !self.regions {
            return 0;
        }
        let Some(i) = k.checked_sub(1) else {
            return 0;
        };
        let at = |v: &[usize]| {
            v.get(i.min(v.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0)
        };
        at(&self.tiles)
            .saturating_mul(TILE_BYTES)
            .saturating_add(at(&self.refs).saturating_mul(TILE_REF_BYTES))
            .saturating_add(self.intervals.saturating_mul(16))
            .saturating_add(at(&self.feeds).saturating_mul(LOG_ENTRY_BYTES))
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
                    let ivs = usize::try_from(r.intervals()).unwrap_or(usize::MAX);
                    self.intervals = self.intervals.max(ivs);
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

    /// The stock after [`Play::at`] steps; `None` where the oracle has no stock model, and on
    /// a rotary setup ([`Play::tri_dexel`]).
    pub fn stock(&self) -> Option<&Heightmap> {
        self.player.stock()
    }

    /// A rotary setup's tri-dexel stock after [`Play::at`] steps (M6.17); `None` on a table
    /// setup.
    pub fn tri_dexel(&self) -> Option<&TriDexel> {
        self.player.tri_dexel()
    }

    /// A box, in the workpiece frame, every tri-dexel ray that changed in the last
    /// [`Play::serve`] passes through; `None` when none did or after a whole grid
    /// ([`Change::Full`]). Rays through it may be unchanged.
    pub fn tri_dexel_changed(&self) -> Option<(Vec3, Vec3)> {
        self.tri_changed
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
        self.keyframes
            .iter()
            .map(|kf| model_bytes(&kf.1).saturating_add(self.region_cost(kf.0)))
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
                    self.player.take_changed_tri_dexel();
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
                self.tri_changed = None;
                let changed = self.advance(reached, cancel)?;
                self.span = Some((f, reached));
                Ok((reached, Change::Cells(changed)))
            }
            _ => {
                self.seek_checked(to, cancel)?;
                self.tri_changed = None;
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
        self.tri_changed = None;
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
                let ran = self.player.advance_to_cancellable(p, cancel);
                // What changed before a cancel is still this call's (the player stays there).
                if let Some((lo, hi)) = self.player.take_changed_tri_dexel() {
                    self.tri_changed = Some(match self.tri_changed {
                        Some((a, b)) => (a.min(lo), b.max(hi)),
                        None => (lo, hi),
                    });
                }
                ran.map_err(oracle_error)?;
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
        if self.cap == 0 || (self.stock().is_none() && self.tri_dexel().is_none()) {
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

/// How far a thread mill's moves add region tiles from its axis, mm: the larger of its crest
/// and shank radius, the oracle's pad (`thread_region::RegionLog::record_mill`). A number that
/// is not finite reaches everywhere.
fn mill_reach(t: &pathcraft_tool::Tool) -> f64 {
    let widest = t.effective_diameter().max(t.shank_d);
    if widest.is_finite() {
        widest / 2.0
    } else {
        f64::INFINITY
    }
}

/// The edge of the oracle's region tiles, mm: 64 cells of `cell_thread_mm` (0.02 mm when the
/// tolerances cannot be read, the shipped value).
fn region_tile_mm() -> f64 {
    let cell = pathcraft_oracle::Tolerances::owner().map_or(0.02, |t| t.cell_thread_mm);
    64.0 * cell
}

/// What [`step_geometry`] gives, per step of the timeline.
struct StepGeometry {
    extents: Vec<[f64; 4]>,
    mill_box: Vec<Option<[f64; 4]>>,
    tiles: Vec<usize>,
    refs: Vec<usize>,
}

/// An empty rectangle, which any union replaces.
const EMPTY: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn grown(a: [f64; 4], r: f64) -> [f64; 4] {
    [a[0] - r, a[1] - r, a[2] + r, a[3] + r]
}

/// The region tiles a thread mill's moves reach, counted as the oracle adds them
/// (`thread_region::RegionLog::record_mill`): each move's rectangle (a line's, or a G17 arc's
/// whole circle), grown by the mill's pad, on the tile lattice. Past
/// [`pathcraft_oracle::thread_region::MAX_TILE_REFS`] references in all, or a move of more than
/// 10⁶ tiles, the oracle gives the region up, and the count is `full`.
struct TileCount {
    set: std::collections::BTreeSet<(i64, i64)>,
    refs: usize,
    full: bool,
    tile: f64,
}

impl TileCount {
    fn add(&mut self, rect: [f64; 4], pad: f64) {
        if self.full {
            return;
        }
        let s = self.tile;
        let (i0, i1) = (((rect[0] - pad) / s).floor(), ((rect[2] + pad) / s).floor());
        let (j0, j1) = (((rect[1] - pad) / s).floor(), ((rect[3] + pad) / s).floor());
        let n = (i1 - i0 + 1.0) * (j1 - j0 + 1.0);
        if !(n.is_finite() && (1.0..=1e6).contains(&n) && i0.abs() < 1e12 && j0.abs() < 1e12) {
            self.full = true;
            return;
        }
        self.refs = self.refs.saturating_add(n as usize);
        if self.refs > pathcraft_oracle::thread_region::MAX_TILE_REFS {
            self.full = true;
            return;
        }
        for i in i0 as i64..=i1 as i64 {
            for j in j0 as i64..=j1 as i64 {
                self.set.insert((i, j));
            }
        }
    }
}

/// Per step of `t` ([`Play::extents`], [`Play::mill_box`], [`Play::tiles`], [`Play::refs`]):
/// `mills` the pad of the thread mill at each step ([`mill_reach`]), `reach` the widest of any
/// tool, `tile` the region's tile edge. A chord of an arc lies within `t.tol` of its arc and,
/// cut at most a quarter turn (the oracle's `ArcPath::chord_count`), within `tan(π/8)/2 < 0.21`
/// of its length; it is grown by the smaller of the two (0.25 of its length, for a margin over
/// helix drift). A thread mill's arc counts as its whole circle, as the oracle's region takes
/// it. The work is bounded by the oracle's own cap on tile references; `cancelled` once
/// `cancel` is set.
fn step_geometry(
    t: &crate::sim::Timeline,
    mills: &[Option<f64>],
    reach: f64,
    tile: f64,
    cancel: &Cancel,
) -> Result<StepGeometry, CommandError> {
    let n = t.steps.len();
    let mut out = StepGeometry {
        extents: Vec::with_capacity(n),
        mill_box: Vec::with_capacity(n),
        tiles: Vec::with_capacity(n),
        refs: Vec::with_capacity(n),
    };
    let mut count = TileCount {
        set: std::collections::BTreeSet::new(),
        refs: 0,
        full: !(tile.is_finite() && tile > 0.0),
        tile,
    };
    let mut mill_box: Option<[f64; 4]> = None;
    let mut arcs = t.arcs.iter().peekable();
    let mut first = 0usize;
    for (k, s) in t.steps.iter().enumerate() {
        if k % 1024 == 0 {
            cancel.check().map_err(|_| crate::cancelled())?;
        }
        let mill = mills.get(k).copied().flatten();
        let end = s.end.min(t.classes.len());
        let mut ext = EMPTY;
        if let Some(p) = t.points.get(first) {
            ext = union(ext, [p.p.x, p.p.y, p.p.x, p.p.y]);
        }
        // A thread mill's move as the oracle adds it to the region (its pad below).
        let mut moves: Vec<[f64; 4]> = Vec::new();
        for i in first..end {
            let (Some(a), Some(b), Some(&c)) =
                (t.points.get(i), t.points.get(i + 1), t.classes.get(i))
            else {
                continue;
            };
            let (a, b) = (a.p, b.p);
            // At least the chord's length (no `hypot`: architecture §10).
            let len = (b.x - a.x)
                .abs()
                .max((b.y - a.y).abs())
                .max((b.z - a.z).abs())
                * 1.75;
            let arc = c & crate::sim::ARC_FLAG != 0;
            let stray = if arc { (0.25 * len).min(t.tol) } else { 0.0 };
            let seg = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
            ext = union(ext, grown(seg, stray));
            // The oracle adds a thread mill's feed moves to the region, not its rapids; an
            // arc's below.
            if mill.is_some() && !arc && c & 0x0f == crate::sim::seg::FEED {
                moves.push(seg);
            }
        }
        while let Some(a) = arcs.peek() {
            if a.end > s.end {
                break;
            }
            // An arc out of the G17 plane is refused for a thread mill (no region).
            if let (Some(_), Some([cx, cy, r])) = (mill, a.circle) {
                moves.push([cx - r, cy - r, cx + r, cy + r]);
            }
            arcs.next();
        }
        if let Some(pad) = mill {
            for m in moves {
                // 1 mm over the oracle's pad for the reach of its columns.
                let g = grown(m, pad + 1.0);
                mill_box = Some(mill_box.map_or(g, |b| union(b, g)));
                count.add(m, pad);
            }
        }
        out.extents.push(grown(ext, reach));
        out.mill_box.push(mill_box);
        out.tiles.push(if count.full {
            usize::MAX
        } else {
            count.set.len()
        });
        out.refs
            .push(if count.full { usize::MAX } else { count.refs });
        first = s.end;
    }
    Ok(out)
}

/// The estimate of one region tile in a keyframe's player, bytes: 64 × 64 columns of 96 bytes
/// (a height before the first mill move, a column and its intervals: about 72 bytes measured
/// on the M6 block's thread), and 128 for its entries in the region's tile set and tile map.
const TILE_BYTES: usize = 64 * 64 * 96 + 128;
/// The estimate of one entry of the region's move log, bytes.
const LOG_ENTRY_BYTES: usize = 128;
/// The estimate of one tile reference of a thread mill's move (an 8-byte index in a vector
/// that grows by doubling), bytes.
const TILE_REF_BYTES: usize = 16;

/// Per step of `t`: the entries of the oracle's region move log once it has run: a straight
/// feed move one, an arc the chords the oracle cuts it into ([`crate::sim::TimelineArc::chords`])
/// with a quarter more and one for a margin (a thread mill's arc is one entry there).
fn step_feeds(t: &crate::sim::Timeline) -> Vec<usize> {
    let mut n = 0usize;
    let mut first = 0usize;
    let mut arcs = t.arcs.iter().map(|a| (a.end, a.chords)).peekable();
    t.steps
        .iter()
        .map(|s| {
            let class = t
                .classes
                .get(first..s.end.min(t.classes.len()))
                .unwrap_or(&[]);
            let straight = class
                .iter()
                .filter(|&&c| c & 0x0f == crate::sim::seg::FEED && c & crate::sim::ARC_FLAG == 0)
                .count();
            n = n.saturating_add(straight);
            while let Some(&(end, k)) = arcs.peek() {
                if end > s.end {
                    break;
                }
                n = n.saturating_add(k.saturating_add(k / 4).saturating_add(1));
                arcs.next();
            }
            first = s.end;
            n
        })
        .collect()
}

/// Per step of `t`: the reach ([`mill_reach`]) of the tool loaded when the oracle judges it as
/// a thread mill (`sim_region::is_mill`).
fn mill_steps(sim: &Simulation, t: &crate::sim::Timeline) -> Vec<Option<f64>> {
    let mut out = vec![None; t.steps.len()];
    for (i, &(first, tool)) in t.tools.iter().enumerate() {
        let end = t.tools.get(i + 1).map_or(out.len(), |n| n.0).min(out.len());
        let mill = sim
            .input
            .tools
            .get(&tool)
            .filter(|t| crate::sim_region::is_mill(t))
            .map(mill_reach);
        if let Some(slots) = out.get_mut(first.min(end)..end) {
            slots.fill(mill);
        }
    }
    out
}

/// The most keyframes for a grid of `cells` oracle cells: as many as fit
/// [`KEYFRAME_BUDGET`], at most [`MAX_KEYFRAMES`] (none for a grid above the budget).
pub fn keyframe_cap(cells: usize) -> usize {
    keyframe_cap_bytes(cells.saturating_mul(KEYFRAME_BYTES_PER_CELL))
}

/// The most keyframes of `each` bytes within the budget.
pub fn keyframe_cap_bytes(each: usize) -> usize {
    (KEYFRAME_BUDGET / each.max(1)).min(MAX_KEYFRAMES)
}

/// The bytes of the stock model `player` holds: a rotary setup's tri-dexel stock
/// (`TriDexel::memory_bytes`, its rays' intervals as the oracle counts them), else
/// [`KEYFRAME_BYTES_PER_CELL`] per cell of the heightmap.
fn model_bytes(player: &StockPlayer) -> usize {
    match player.tri_dexel() {
        Some(t) => t.memory_bytes(),
        None => player
            .stock()
            .map_or(0, |s| s.grid.cells())
            .saturating_mul(KEYFRAME_BYTES_PER_CELL),
    }
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
