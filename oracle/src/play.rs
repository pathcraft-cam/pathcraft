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
use crate::tolerances::Tolerances;
use crate::verify::FileState;
use crate::verify::InputRef;
use crate::verify::Run;
use crate::verify::SnapshotAt;
use pathcraft_gcode as gcode;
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
/// - It only moves forward. To go back, keep a clone (a keyframe) and advance from it; clones
///   share the program text, the input and the current file's reading.
#[derive(Clone)]
pub struct StockPlayer {
    files: Arc<[ProgramFile]>,
    /// `None` where the oracle has no stock model ([`crate::stock_snapshots`] returns `None`).
    run: Option<Run<'static>>,
    pos: SnapshotAt,
    /// The file at `pos.file`, once entered.
    cur: Option<Current>,
    /// Cells changed since [`StockPlayer::take_changed`] was last called.
    changed: Option<CellRect>,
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
}

impl FileReading {
    fn new(run: &Run<'_>, text: &[u8]) -> FileReading {
        let mut fr = FileReading {
            events: Vec::new(),
            counts: Vec::new(),
            ends: Vec::new(),
            failed: None,
            needs_start: false,
        };
        let (profile, limits) = run.reading();
        let machine = run.machine();
        let mut r = match gcode::Reader::new(text, &profile, &machine, &limits) {
            Ok(r) => r,
            Err(_) => {
                fr.failed = Some(0);
                return fr;
            }
        };
        let mut ok = r.check_end().is_ok();
        fr.ends.push((0, ok));
        let mut count = 0usize;
        let mut cut = false;
        loop {
            match r.next_line() {
                Ok(Some(n)) => {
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
        fr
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
            );
            run.stock().is_some().then_some(run)
        });
        StockPlayer {
            files,
            run,
            pos: SnapshotAt { file: 0, line: 0 },
            cur: None,
            changed: None,
        }
    }

    /// Where it is now: after the first `line` lines of file `file`.
    pub fn position(&self) -> SnapshotAt {
        self.pos
    }

    /// The stock after the moves run so far; `None` where the oracle has no stock model.
    pub fn stock(&self) -> Option<&Heightmap> {
        self.run.as_ref().and_then(|r| r.stock())
    }

    /// The smallest rectangle holding every cell whose height (or blame) changed since the last
    /// call, or since the player was made; then it forgets them. `None` when none changed. It
    /// reaches no further than the cells the moves lowered and, where a file stops reading, the
    /// cells put back to the stock from before it; cells inside it may be unchanged (it is one
    /// rectangle, not a list of cells).
    pub fn take_changed(&mut self) -> Option<CellRect> {
        self.changed.take()
    }

    /// Runs the moves up to and including line `at.line` of file `at.file` (past its last
    /// line: the whole file). Errors: `at` names no file, or lies before
    /// [`StockPlayer::position`]; the player is then unchanged.
    pub fn advance_to(&mut self, at: SnapshotAt) -> Result<(), Unsupported> {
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
        if self.run.is_none() {
            self.pos = at;
            return Ok(());
        }
        while self.pos.file < at.file {
            self.seek(usize::MAX)?;
            self.pos = SnapshotAt {
                file: self.pos.file.saturating_add(1),
                line: 0,
            };
            self.cur = None;
        }
        self.seek(at.line)?;
        self.pos = at;
        Ok(())
    }

    /// Moves to line `line` of the current file (not before the current line).
    fn seek(&mut self, line: usize) -> Result<(), Unsupported> {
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
                let st = run.begin_file(self.pos.file, file, &mut col);
                Current {
                    reading: Arc::new(FileReading::new(run, &file.text)),
                    st,
                    applied: 0,
                    start: None,
                    touched: None,
                }
            }
        };
        let reading = Arc::clone(&cur.reading);
        if reading.reads(line) {
            let k = reading.count(line);
            if k > cur.applied {
                if cur.applied == 0 && reading.needs_start && cur.start.is_none() {
                    cur.start = Some(Box::new((run.clone(), cur.st.clone())));
                }
                for ev in reading.events.get(cur.applied..k).unwrap_or(&[]) {
                    run.event(&mut cur.st, ev, &mut col);
                }
                cur.applied = k;
                let c = run.changed.take();
                cur.touched = union_rect(cur.touched, c);
                self.changed = union_rect(self.changed, c);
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
            *run = r;
            cur.st = st;
            cur.applied = 0;
            self.changed = union_rect(self.changed, cur.touched.take());
        }
        self.cur = Some(cur);
        Ok(())
    }
}
