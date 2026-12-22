//! Simulation playback (docs/oracle.md §2 step 3, "Playback"): the oracle's stock of a
//! sequence, advanced forward on demand by the moves played since the last call, with the cells
//! they changed. Every stock it shows is bit for bit the one [`crate::stock_snapshots`] returns
//! for the same point.
//!
//! Why it is the same stock. The reader takes lines forward only, and nothing a line gives
//! depends on the lines after it ([`gcode::Reader`]). So reading a file cut after its first `L`
//! lines fails exactly when one of those lines fails or a `%` opened in them is still open, and
//! otherwise gives the events of those lines. `stock_snapshots`' rules (whole-file events where
//! the cut-off reading agrees with them, the cut-off sequence itself where it does not) then
//! come to one rule: the stock at line `L` of file `f` is the stock before `f`, plus the events
//! of `f`'s first `L` lines if they read cleanly, and plus nothing otherwise. The stock before
//! `f` is that rule at the end of every earlier file. The player keeps the reading of the file
//! it is in, line by line, and applies its events as that rule asks.

use crate::heightmap::CellRect;
use crate::heightmap::Heightmap;
use crate::heightmap::Unsupported;
use crate::heightmap::union_rect;
use crate::input::ProgramFile;
use crate::input::VerifyInput;
use crate::report::Collector;
use crate::report::code;
use crate::thread_region::RegionBudget;
use crate::thread_region::RegionRect;
use crate::thread_region::RegionStock;
use crate::tolerances::Tolerances;
use crate::tridexel::TriDexel;
use crate::verify::FileState;
use crate::verify::InputRef;
use crate::verify::Run;
use crate::verify::SnapshotAt;
use crate::verify::cancelled;
use crate::verify::region_stop;
use pathcraft_gcode as gcode;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_geom::Vec3;
use std::sync::Arc;

/// The oracle's stock simulation of a sequence, advanced forward on demand (simulation
/// playback). It starts before the first line of the first file.
///
/// - After [`StockPlayer::advance_to`]`(p)`, [`StockPlayer::stock`] is bit for bit
///   [`crate::stock_snapshots`]`(files, input, &[p])[0]`, heights and blame tags, including its
///   fallback cases (a reading error, an unclosed `%`, a point in a file that does not read).
/// - One `advance_to` runs the moves between the two points and nothing before them. Entering a
///   file reads that file once (no sweeping). Only what changes the stock runs, as in
///   `stock_snapshots`: no report, no comparison with the part, no rapid, fixture or exact
///   checks.
/// - Memory: one stock model, plus the reading of the file it is in (its events). The one
///   exception is a file whose reading fails after lines that cut: while in it, the player also
///   keeps the stock from before it, because the points from the failure on show that stock.
///   Once [`StockPlayer::region`] is asked for, it also keeps the thread region's tiles, held
///   to [`crate::MAX_SNAPSHOT_CELLS`] entries (docs/oracle.md, "The thread region's stock").
/// - [`StockPlayer::advance_to_cancellable`] stops early when its token is set: it then sits at
///   a point between the two, its stock still bit for bit `stock_snapshots`' there.
/// - It only moves forward. To go back, keep a clone (a keyframe) and advance from it; clones
///   share the program text, the input and the current file's reading.
#[derive(Clone)]
pub struct StockPlayer {
    files: Arc<[ProgramFile]>,
    /// `None` where the oracle has no stock model: neither [`crate::stock_snapshots`] nor
    /// [`crate::tri_dexel_snapshots`] has one.
    run: Option<Run<'static>>,
    pos: SnapshotAt,
    /// The file at `pos.file`, once entered.
    cur: Option<Current>,
    /// Cells changed since [`StockPlayer::take_changed`] was last called.
    changed: Option<CellRect>,
    /// The box of tri-dexel rays changed since [`StockPlayer::take_changed_tri_dexel`].
    tri_changed: Option<(Vec3, Vec3)>,
}

/// The smallest box holding both.
fn union_box(a: Option<(Vec3, Vec3)>, b: Option<(Vec3, Vec3)>) -> Option<(Vec3, Vec3)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, None) => a,
        (None, b) => b,
    }
}

/// The player inside one file.
#[derive(Clone)]
struct Current {
    reading: Arc<FileReading>,
    st: FileState,
    /// Events of `reading` applied to the stock, from the first.
    applied: usize,
    /// The run as it was before this file, kept only when `reading.needs_start` and events
    /// have been applied.
    start: Option<Box<(Run<'static>, FileState)>>,
    /// Cells changed since the file started.
    touched: Option<CellRect>,
    /// The box of tri-dexel rays changed since the file started.
    tri_touched: Option<(Vec3, Vec3)>,
}

/// A file's reading, line by line.
struct FileReading {
    events: Vec<gcode::Event>,
    /// `(line, events read through it)` at each line where the number changes, lines rising.
    counts: Vec<(usize, usize)>,
    /// `(line, the end-of-text check passes after it)` at line 0 and at each change.
    ends: Vec<(usize, bool)>,
    /// The line whose reading failed (0: the reader refused the profile or machine).
    failed: Option<usize>,
    /// A point applies events and a later point needs the stock from before the file.
    needs_start: bool,
    /// The reader's `rotary_set` over the lines read (review of #609, B2).
    rotary_set: [Option<usize>; 3],
}

/// Lines read between two cancellation checkpoints while entering a file.
const LINES_PER_CHECK: usize = 4096;

impl FileReading {
    /// `None`: `cancel` was set while it read.
    fn new(run: &Run<'_>, text: &[u8], cancel: &Cancel) -> Option<FileReading> {
        let mut fr = FileReading {
            events: Vec::new(),
            counts: Vec::new(),
            ends: Vec::new(),
            failed: None,
            needs_start: false,
            rotary_set: [None; 3],
        };
        let (profile, limits) = run.reading();
        let machine = run.machine();
        let mut r = match gcode::Reader::new(text, &profile, &machine, &limits) {
            Ok(r) => r,
            Err(_) => {
                fr.failed = Some(0);
                return Some(fr);
            }
        };
        let mut ok = r.check_end().is_ok();
        fr.ends.push((0, ok));
        let mut count = 0usize;
        let mut cut = false;
        loop {
            match r.next_line() {
                Ok(Some(n)) => {
                    if n % LINES_PER_CHECK == 0 && cancel.check().is_err() {
                        return None;
                    }
                    let k = r.events().len();
                    if k != count {
                        count = k;
                        fr.counts.push((n, k));
                    }
                    let now = r.check_end().is_ok();
                    if now != ok {
                        ok = now;
                        fr.ends.push((n, now));
                    }
                    if ok && k > 0 {
                        cut = true;
                    } else if !ok && cut {
                        fr.needs_start = true;
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    fr.failed = Some(r.line());
                    fr.needs_start |= cut;
                    break;
                }
            }
        }
        fr.events = r.events().to_vec();
        fr.rotary_set = r.rotary_set();
        Some(fr)
    }

    /// Whether the file's first `line` lines read without an error.
    fn reads(&self, line: usize) -> bool {
        if self.failed.is_some_and(|e| line >= e) {
            return false;
        }
        let i = self.ends.partition_point(|&(l, _)| l <= line);
        i.checked_sub(1)
            .and_then(|i| self.ends.get(i))
            .is_some_and(|&(_, ok)| ok)
    }

    /// The number of events of the file's first `line` lines.
    fn count(&self, line: usize) -> usize {
        let i = self.counts.partition_point(|&(l, _)| l <= line);
        i.checked_sub(1)
            .and_then(|i| self.counts.get(i))
            .map_or(0, |&(_, k)| k)
    }
}

impl StockPlayer {
    /// A player for `files` with `input`, as [`crate::stock_snapshots`] sees them: the same
    /// tolerances, grid, cell cap and reading. It copies both; [`StockPlayer::shared`] does not.
    pub fn new(files: &[ProgramFile], input: &VerifyInput) -> StockPlayer {
        StockPlayer::shared(files.into(), Arc::new(input.clone()))
    }

    /// [`StockPlayer::new`] on files and an input the caller already shares.
    pub fn shared(files: Arc<[ProgramFile]>, input: Arc<VerifyInput>) -> StockPlayer {
        let run = Tolerances::owner().ok().and_then(|tol| {
            let run = Run::new(
                InputRef::Shared(input),
                &tol,
                &mut Collector::default(),
                false,
                &Cancel::never(),
            );
            (run.stock().is_some() || run.tri_dexel().is_some()).then_some(run)
        });
        StockPlayer {
            files,
            run,
            pos: SnapshotAt { file: 0, line: 0 },
            cur: None,
            changed: None,
            tri_changed: None,
        }
    }

    /// Where it is now: after the first `line` lines of file `file`.
    pub fn position(&self) -> SnapshotAt {
        self.pos
    }

    /// The bytes the player's stock models hold (issue #44): the heightmap (8 per cell), a
    /// rotary setup's tri-dexel (8 per ray entry and interval), and the thread region's move
    /// log and the tiles it keeps (48 per tile cell, 16 per interval), in the units
    /// [`crate::MAX_SNAPSHOT_CELLS`] and the region's budget count them. The program's text and
    /// its readings are shared between clones (`Arc`) and not counted. 0 without a stock model.
    pub fn memory_bytes(&self) -> usize {
        self.run.as_ref().map_or(0, |r| r.memory_bytes())
    }

    /// The stock after the moves run so far; `None` where the oracle has no stock model, and
    /// on a rotary setup, whose judged stock is [`StockPlayer::tri_dexel`].
    pub fn stock(&self) -> Option<&Heightmap> {
        self.run
            .as_ref()
            .filter(|r| r.tri_dexel().is_none())
            .and_then(|r| r.stock())
    }

    /// The tri-dexel stock of a rotary setup after the moves run so far, bit for bit
    /// [`crate::tri_dexel_snapshots`]`(files, input, &[p])[0]` at the player's position `p`
    /// (M6.10): the full 3-D stock, Z, X and Y rays. `None` on a table setup, where the
    /// tri-dexel is not the judged stock ([`StockPlayer::stock`] and [`StockPlayer::region`]
    /// are).
    pub fn tri_dexel(&self) -> Option<&TriDexel> {
        self.run.as_ref().and_then(|r| r.tri_dexel())
    }

    /// A box, in the workpiece frame, that every tri-dexel ray whose intervals changed since
    /// the last call (or since the player was made) passes through; then it forgets it.
    /// `None` when no feed move reached the stock (a move may reach it and remove nothing).
    /// Where a file stops reading, it covers the rays put back to the stock from before it.
    /// Rays through it may be unchanged.
    pub fn take_changed_tri_dexel(&mut self) -> Option<(Vec3, Vec3)> {
        self.tri_changed.take()
    }

    /// The thread region's stock after the moves run so far, bit for bit
    /// [`crate::region_snapshots`]`(files, input, &[p])[0]` at the player's position `p`
    /// (M5.48); `None` where that has none. The region's tiles are kept between calls and
    /// stepped by the moves run since, so a call costs the moves since the last one (a tile the
    /// region gained replays the moves before it). Errors: [`code::CANCELLED`] once `cancel` is
    /// set, and [`code::INVALID_INPUT`] when the region's stock or its kept tiles would hold
    /// more than [`crate::MAX_SNAPSHOT_CELLS`] entries; either way the kept tiles are dropped,
    /// and the next call replays them.
    pub fn region(&mut self, cancel: &Cancel) -> Result<Option<RegionStock>, Unsupported> {
        let Some(run) = self.run.as_mut() else {
            return Ok(None);
        };
        run.region_stock(cancel, &mut RegionBudget::new())
            .map_err(region_stop)
    }

    /// The smallest rectangle of the region's cells holding every column whose material may
    /// have changed between the last two [`StockPlayer::region`] results (or since the first);
    /// then it forgets them. `None` when none changed.
    pub fn take_changed_region(&mut self) -> Option<RegionRect> {
        self.run.as_mut().and_then(|r| r.take_region_changed())
    }

    /// The smallest rectangle holding every cell whose height (or blame) changed since the last
    /// call, or since the player was made; then it forgets them. `None` when none changed. It
    /// reaches no further than the cells the moves lowered and, where a file stops reading, the
    /// cells put back to the stock from before it; cells inside it may be unchanged (it is one
    /// rectangle, not a list of cells).
    pub fn take_changed(&mut self) -> Option<CellRect> {
        let c = self.changed.take();
        if self.tri_dexel().is_some() {
            return None; // a rotary setup has no heightmap to show
        }
        c
    }

    /// Runs the moves up to and including line `at.line` of file `at.file` (past its last
    /// line: the whole file). Errors: `at` names no file, or lies before
    /// [`StockPlayer::position`]; the player is then unchanged.
    pub fn advance_to(&mut self, at: SnapshotAt) -> Result<(), Unsupported> {
        self.advance_to_cancellable(at, &Cancel::never())
    }

    /// [`StockPlayer::advance_to`] that checks `cancel` between the lines it runs (and every
    /// few thousand lines while it reads a file it enters). Once the token is set it returns the
    /// error [`code::CANCELLED`] and stays at the last point it reached, at or after where it
    /// started and before `at`: [`StockPlayer::position`] says where, its stock is bit for bit
    /// `stock_snapshots`' at that point, and [`StockPlayer::take_changed`] covers the cells
    /// changed on the way. It stops only at a point whose stock it holds, so a set token may
    /// still let it run on to the next such point. Uncancelled, it is
    /// [`StockPlayer::advance_to`].
    pub fn advance_to_cancellable(
        &mut self,
        at: SnapshotAt,
        cancel: &Cancel,
    ) -> Result<(), Unsupported> {
        let bad = |m: String| Unsupported {
            code: code::INVALID_INPUT,
            message: m,
        };
        if at.file >= self.files.len() {
            return Err(bad(format!(
                "playback point names file {}, but the sequence has {} file(s)",
                at.file,
                self.files.len()
            )));
        }
        if at < self.pos {
            return Err(bad(format!(
                "playback only moves forward: file {} line {} is before file {} line {}",
                at.file, at.line, self.pos.file, self.pos.line
            )));
        }
        cancel.check().map_err(cancelled)?;
        if self.run.is_none() {
            self.pos = at;
            return Ok(());
        }
        while self.pos.file < at.file {
            self.seek(usize::MAX, cancel)?;
            // The stock before the next file is the stock after this one.
            self.pos = SnapshotAt {
                file: self.pos.file.saturating_add(1),
                line: 0,
            };
            self.cur = None;
            if self.pos < at {
                cancel.check().map_err(cancelled)?;
            }
        }
        self.seek(at.line, cancel)?;
        self.pos = at;
        Ok(())
    }

    /// Moves to line `line` of the current file (not before the current line). Cancelled, it
    /// leaves the player at a point it reached on the way (`self.pos` set to it).
    fn seek(&mut self, line: usize, cancel: &Cancel) -> Result<(), Unsupported> {
        let Some(run) = self.run.as_mut() else {
            return Ok(());
        };
        let mut col = Collector::default();
        let mut cur = match self.cur.take() {
            Some(c) => c,
            None => {
                let Some(file) = self.files.get(self.pos.file) else {
                    return Ok(());
                };
                // Read first: a cancel while reading leaves the run untouched.
                let reading = FileReading::new(run, &file.text, cancel)
                    .ok_or_else(|| cancelled(Cancelled))?;
                let mut st = run.begin_file(self.pos.file, file, &mut col);
                st.rotary_set = reading.rotary_set;
                Current {
                    reading: Arc::new(reading),
                    st,
                    applied: 0,
                    start: None,
                    touched: None,
                    tri_touched: None,
                }
            }
        };
        let reading = Arc::clone(&cur.reading);
        let from = self.pos.line;
        let mut stopped = None;
        if reading.reads(line) {
            let k = reading.count(line);
            if k > cur.applied {
                if cur.applied == 0 && reading.needs_start && cur.start.is_none() {
                    cur.start = Some(Box::new((run.clone(), cur.st.clone())));
                }
                let first = cur.applied;
                for (j, ev) in reading.events.iter().enumerate().take(k).skip(first) {
                    // A point to stop at: the line before this event's, past the start, where
                    // the stock is the events so far (they are all of its lines' events, and its
                    // lines read).
                    if j > first {
                        let before = ev.line.saturating_sub(1);
                        if before >= from
                            && reading.count(before) == j
                            && reading.reads(before)
                            && cancel.check().is_err()
                        {
                            stopped = Some(before);
                            break;
                        }
                    }
                    run.event(&mut cur.st, ev, &mut col);
                    cur.applied = j + 1;
                }
                let c = run.changed.take();
                cur.touched = union_rect(cur.touched, c);
                self.changed = union_rect(self.changed, c);
                let t = run.take_tri_changed();
                cur.tri_touched = union_box(cur.tri_touched, t);
                self.tri_changed = union_box(self.tri_changed, t);
            }
        } else if cur.applied > 0 {
            // The points from here on show the stock from before the file.
            let Some(start) = cur.start.take() else {
                self.cur = Some(cur);
                return Err(Unsupported {
                    code: code::INVALID_INPUT,
                    message: "playback lost the stock from before the file (an oracle defect)"
                        .to_owned(),
                });
            };
            let (r, st) = *start;
            // The region's columns go back too: the restored run's cache knows nothing of the
            // file's moves, so it reports both regions, the abandoned one and its own.
            let gone = run.region_rect();
            *run = r;
            let back = run.region_rect();
            let both = match (gone, back) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            };
            if let Some(both) = both {
                run.mark_region_changed(both);
            }
            cur.st = st;
            cur.applied = 0;
            self.changed = union_rect(self.changed, cur.touched.take());
            self.tri_changed = union_box(self.tri_changed, cur.tri_touched.take());
        }
        self.cur = Some(cur);
        if let Some(line) = stopped {
            self.pos.line = line;
            return Err(cancelled(Cancelled));
        }
        Ok(())
    }
}
