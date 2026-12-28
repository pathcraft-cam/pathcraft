//! Cancelling the oracle (issue #213): `verify_sequence_cancellable`, `stock_snapshots_cancellable`
//! and `StockPlayer::advance_to_cancellable` take a `geom::Cancel` token.
//!
//! - Uncancelled, each returns exactly what its plain form returns (report JSON, stock bits).
//! - Cancelled at a checkpoint, a verification returns `Err(Cancelled)` and never a
//!   report, and a snapshot call returns the error `cancelled` and never a stock.
//! - A player cancelled at any of its checkpoints stops at a point between where it was and where it
//!   was asked to go, with `stock_snapshots`' stock there and `take_changed` covering the cells
//!   that changed. Advanced on from there, it reaches the stock it would have reached anyway.
//!
//! Checked at sampled checkpoints (every player checkpoint) of hand-written programs (facing, arcs, a split job, a file that
//! fails to read after cutting, an unclosed `%`) and at checkpoints spread over every corpus
//! program in `tests/golden` (the three longest are verified uncancelled only, [`ONCE`]).

mod common;
mod corpus;
use common::thread::*;
use common::*;
use corpus::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Cancelled;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::heightmap::Grid;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::stock_snapshots;
use pathcraft_oracle::stock_snapshots_cancellable;
use pathcraft_oracle::tri_dexel_snapshots;
use pathcraft_oracle::verify_sequence_cancellable;
use pathcraft_oracle::verify_sequence_with_stock;
use pathcraft_oracle::verify_threads;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

/// Every cell's height bits and blame tag.
fn bytes(h: Option<&Heightmap>) -> Option<(Grid, Vec<(u32, u32)>)> {
    let h = h?;
    let g = h.grid;
    let mut out = Vec::with_capacity(g.cells());
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (z, tag) = h.cell(i, j).unwrap();
            out.push((z.to_bits(), tag));
        }
    }
    Some((g, out))
}

fn file(name: &str, lines: &[String], tool: Option<u32>) -> ProgramFile {
    ProgramFile {
        name: name.into(),
        text: text(lines),
        tool,
    }
}

/// A plate on 0.25 mm cells: where a run stops does not depend on the cell size, and a run per
/// checkpoint stays fast.
fn plate() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    );
    inp.resolution.cell = 0.25;
    inp
}

fn arcs() -> Vec<String> {
    program(&[
        "G0 X20 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
        "G1 X27 F800".to_owned(),
        "G2 X27 Y20 Z-1 I-7 J0 F800".to_owned(),
        "G2 X27 Y20 Z-2 I-7 J0".to_owned(),
        "G2 X27 Y20 I-7 J0".to_owned(),
        "G3 X13 Y20 I-7 J0".to_owned(),
        "G1 X20 Y20".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

/// Hand-written sequences: (what, files).
fn sequences() -> Vec<(&'static str, Vec<ProgramFile>)> {
    let face = program(&facing(-3.0, 43.0, -3.0, 43.0, -0.5, 5.0));
    // A file that cuts, then fails to read: from the failing line on, the stock from before it.
    let mut broken = program(&facing(-3.0, 43.0, -3.0, 20.0, -1.0, 5.0));
    let end = broken.len() - 2;
    broken.insert(end, "G1 X10 Q7".to_owned());
    // An unclosed `%` after cutting.
    let mut open = vec!["%".to_owned()];
    open.extend(program(&facing(-3.0, 43.0, 20.0, 43.0, -1.0, 5.0)));
    vec![
        ("facing", vec![file("face", &face, None)]),
        ("arcs", vec![file("arcs", &arcs(), None)]),
        (
            "split job, a file that fails to read, an unclosed %",
            vec![
                file("face", &face, None),
                file("broken", &broken, None),
                file("arcs", &arcs(), None),
                file("open", &open, None),
            ],
        ),
    ]
}

fn json(r: &pathcraft_oracle::Report) -> String {
    serde_json::to_string(r).unwrap()
}

/// Where in the oracle's source a checkpoint is: `file:line`.
type Sites = BTreeSet<String>;

/// The plain verification beside the cancellable one with a token nobody sets: the same report
/// and stock. Returns the checkpoints the cancellable run passed and where they are in the
/// oracle's source. The two runs are independent, so they run side by side.
fn uncancelled(what: &str, files: &[ProgramFile], inp: &VerifyInput) -> (String, u64, Sites) {
    let sites: Arc<Mutex<Sites>> = Arc::default();
    let seen = Arc::clone(&sites);
    let token = Cancel::with_probe(Arc::new(move |at| {
        seen.lock()
            .unwrap()
            .insert(format!("{}:{}", at.file(), at.line()));
    }));
    let ((want, want_stock), (got, stock)) = std::thread::scope(|s| {
        let plain = s.spawn(|| verify_sequence_with_stock(files, inp));
        let got = verify_sequence_cancellable(files, inp, &token).unwrap();
        (plain.join().unwrap(), got)
    });
    assert_eq!(json(&got), json(&want), "{what}: the report");
    assert!(
        bytes(stock.as_ref()) == bytes(want_stock.as_ref()),
        "{what}: the stock"
    );
    let n = token.checks();
    assert!(n > 0, "{what}: no checkpoint");
    let sites = sites.lock().unwrap().clone();
    (json(&want), n, sites)
}

/// The checkpoints an uncancelled verification passes and where they are, after checking that
/// it returns exactly what `verify_sequence_with_stock` returns, that a token set at its last
/// checkpoint stops the run and that one set past it does not (two more runs, side by side).
fn verify_checkpoints(what: &str, files: &[ProgramFile], inp: &VerifyInput) -> (u64, Sites) {
    let (want, n, sites) = uncancelled(what, files, inp);
    let (last, late) = std::thread::scope(|s| {
        let last = s.spawn(|| verify_sequence_cancellable(files, inp, &Cancel::after(n - 1)).err());
        let late = verify_sequence_cancellable(files, inp, &Cancel::after(n))
            .unwrap()
            .0;
        (last.join().unwrap(), late)
    });
    assert_eq!(last, Some(Cancelled), "{what}: at the last checkpoint");
    assert_eq!(json(&late), want, "{what}: past the last checkpoint");
    (n, sites)
}

#[test]
fn verification_cancelled_at_its_checkpoints_returns_no_report() {
    let inp = plate();
    for (what, files) in sequences() {
        let (n, _) = verify_checkpoints(what, &files, &inp);
        for k in sample(n, BY_HAND) {
            assert_eq!(
                verify_sequence_cancellable(&files, &inp, &Cancel::after(k)).err(),
                Some(Cancelled),
                "{what}: checkpoint {k} of {n}"
            );
        }
        // Set before the call (from another thread, say): it does not start.
        let t = Cancel::new();
        t.set();
        assert_eq!(
            verify_sequence_cancellable(&files, &inp, &t).err(),
            Some(Cancelled)
        );
        assert_eq!(t.checks(), 1, "{what}: one checkpoint, then nothing");
    }
}

#[test]
fn verification_checks_between_the_moves_and_in_the_comparison() {
    // A long program passes many checkpoints: more than one per move, and some in the
    // comparison with the part, after the last move.
    let inp = plate();
    let face = program(&facing(-3.0, 43.0, -3.0, 43.0, -0.5, 1.0));
    let moves = face.iter().filter(|l| l.starts_with("G1")).count() as u64;
    let files = vec![file("face", &face, None)];
    let (n, _) = verify_checkpoints("fine facing", &files, &inp);
    assert!(n > moves, "{n} checkpoints for {moves} feed moves");
    // The comparison runs after the simulation: a token set at a checkpoint of the comparison
    // still stops the run, and so does one set in the simulation.
    let sim = Cancel::new();
    let _ = pathcraft_oracle::stock_snapshots_cancellable(
        &files,
        &inp,
        &[SnapshotAt {
            file: 0,
            line: usize::MAX,
        }],
        &sim,
    )
    .unwrap();
    assert!(
        n > sim.checks(),
        "the comparison has checkpoints of its own"
    );
}

/// Checks the snapshot call against `stock_snapshots`, uncancelled and cancelled at the
/// checkpoints `sample(.., m)`.
fn snapshots_cancel(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    at: &[SnapshotAt],
    m: u64,
) {
    let want: Vec<_> = stock_snapshots(files, inp, at)
        .unwrap()
        .iter()
        .map(|h| bytes(h.as_ref()))
        .collect();
    let token = Cancel::new();
    let got: Vec<_> = stock_snapshots_cancellable(files, inp, at, &token)
        .unwrap()
        .iter()
        .map(|h| bytes(h.as_ref()))
        .collect();
    assert!(got == want, "{what}: uncancelled snapshots");
    let n = token.checks();
    assert!(n > 0);
    for k in sample(n, m) {
        let e = stock_snapshots_cancellable(files, inp, at, &Cancel::after(k)).unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "{what}: checkpoint {k} of {n}");
    }
    assert!(stock_snapshots_cancellable(files, inp, at, &Cancel::after(n)).is_ok());
}

/// Checkpoint numbers to cancel at, of `n`: the first `m`, then about `m` spread over the rest
/// (the last one included).
fn sample(n: u64, m: u64) -> Vec<u64> {
    let mut ks: Vec<u64> = (0..n.min(m)).collect();
    if n > m {
        ks.extend((0..=m).map(|i| m + (n - m - 1) * i / m));
    }
    ks.dedup();
    ks
}

/// Checkpoints sampled in the hand-written programs: `sample(n, BY_HAND)`.
const BY_HAND: u64 = 100;
/// Checkpoints sampled per corpus program and call (each is a run of the whole program).
const CORPUS: u64 = 4;

#[test]
fn snapshots_cancelled_at_their_checkpoints_return_no_stock() {
    let inp = plate();
    for (what, files) in sequences() {
        let mut at: Vec<SnapshotAt> = Vec::new();
        for (fi, f) in files.iter().enumerate() {
            let n = lines_of(f);
            at.extend([0, n / 3, n / 2, n + 1].map(|line| SnapshotAt { file: fi, line }));
        }
        snapshots_cancel(what, &files, &inp, &at, BY_HAND);
    }
}

/// A player advanced from `from` to `to` with a token set at each of its checkpoints (`m`:
/// `None`) or at `sample(.., m)`: stopped or not, it sits where `stock_snapshots` has its stock,
/// `take_changed` covers what changed, and advanced on it gets `to`'s stock. Returns the number
/// of checkpoints of the uncancelled advance.
fn player_cancel(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    from: SnapshotAt,
    to: SnapshotAt,
    m: Option<u64>,
) -> u64 {
    let mut base = StockPlayer::new(files, inp);
    base.advance_to(from).unwrap();
    base.take_changed();
    let want_to = bytes(stock_snapshots(files, inp, &[to]).unwrap()[0].as_ref());
    let token = Cancel::new();
    let mut p = base.clone();
    p.advance_to_cancellable(to, &token).unwrap();
    assert_eq!(p.position(), to);
    assert!(bytes(p.stock()) == want_to, "{what}: uncancelled");
    let n = token.checks();
    let ks = m.map_or_else(|| (0..n).collect(), |m| sample(n, m));
    let mut stops = 0;
    for k in ks {
        let mut p = base.clone();
        let before = p.stock().cloned();
        match p.advance_to_cancellable(to, &Cancel::after(k)) {
            Ok(()) => {
                // Its token set where no point lies before `to` to stop at.
                assert_eq!(p.position(), to, "{what}: checkpoint {k}");
            }
            Err(e) => {
                assert_eq!(e.code, code::CANCELLED, "{what}: checkpoint {k}");
                let at = p.position();
                assert!(
                    from <= at && at < to,
                    "{what}: checkpoint {k} stopped at {at:?}"
                );
                stops += 1;
            }
        }
        let at = p.position();
        let want = stock_snapshots(files, inp, &[at]).unwrap();
        assert!(
            bytes(p.stock()) == bytes(want[0].as_ref()),
            "{what}: checkpoint {k}: the stock at {at:?} is not stock_snapshots'"
        );
        let changed = p.take_changed();
        if let (Some(b), Some(now)) = (&before, p.stock()) {
            for j in 0..now.grid.ny {
                for i in 0..now.grid.nx {
                    let (za, ta) = b.cell(i, j).unwrap();
                    let (zb, tb) = now.cell(i, j).unwrap();
                    if za.to_bits() != zb.to_bits() || ta != tb {
                        assert!(
                            changed.is_some_and(|c| c.contains(i, j)),
                            "{what}: checkpoint {k}: cell {i} {j} changed outside {changed:?}"
                        );
                    }
                }
            }
        }
        // On from where it stopped, uncancelled: the same stock as without the stop.
        p.advance_to(to).unwrap();
        assert!(
            bytes(p.stock()) == want_to,
            "{what}: checkpoint {k}, resumed"
        );
    }
    assert!(stops > 0, "{what}: no checkpoint stopped the player");
    n
}

#[test]
fn a_cancelled_player_stops_where_its_stock_is_right() {
    let inp = plate();
    for (what, files) in sequences() {
        let last = files.len() - 1;
        let end = SnapshotAt {
            file: last,
            line: lines_of(&files[last]) + 1,
        };
        let start = SnapshotAt { file: 0, line: 0 };
        player_cancel(what, &files, &inp, start, end, None);
        // From part-way through the first file: it never stops before where it was.
        let mid = SnapshotAt {
            file: 0,
            line: lines_of(&files[0]) / 2,
        };
        player_cancel(what, &files, &inp, mid, end, None);
        // Within the file that fails to read, from past its failure to its end (the stock
        // from before it, then nothing to run).
        if files.len() > 1 {
            let f = SnapshotAt {
                file: 1,
                line: lines_of(&files[1]) - 1,
            };
            let mut p = StockPlayer::new(&files, &inp);
            p.advance_to(f).unwrap();
            let t = Cancel::after(0);
            assert_eq!(
                p.advance_to_cancellable(end, &t).unwrap_err().code,
                code::CANCELLED
            );
            assert_eq!(p.position(), f, "set before the call: it does not move");
        }
    }
}

#[test]
fn a_set_token_leaves_the_player_unchanged_and_errors_come_first() {
    let inp = plate();
    let files = vec![file("arcs", &arcs(), None)];
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(SnapshotAt { file: 0, line: 5 }).unwrap();
    let kept = bytes(p.stock());
    let t = Cancel::new();
    t.set();
    let e = p
        .advance_to_cancellable(SnapshotAt { file: 0, line: 9 }, &t)
        .unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert_eq!(p.position(), SnapshotAt { file: 0, line: 5 });
    assert!(bytes(p.stock()) == kept);
    // A bad point is reported as such, cancelled or not.
    let e = p
        .advance_to_cancellable(SnapshotAt { file: 0, line: 1 }, &t)
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_INPUT);
    let e = p
        .advance_to_cancellable(SnapshotAt { file: 3, line: 1 }, &t)
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_INPUT);
}

/// Corpus programs whose verification runs uncancelled only, the longest: the hemisphere
/// (140 000 checkpoints, all but a few hundred between its moves), the two V-carve drawings,
/// the thread mill on picked faces and the inlay plug. A verification of one of them takes as
/// long as every check of most other programs together; cancelled at its checkpoints, the
/// thread mill alone took 639 s and the plug 101 s on one core (the chain of December 2026),
/// against 30 to 90 s for most others. Names not in this tree yet (they land with their own
/// pull requests) are skipped. The test checks that every checkpoint they pass is one that a
/// program cancelled at its checkpoints passes too (the V-carve letters, 22 and 30, pass the
/// drawings' own; the hand-written thread of [`thread_cancel`] passes the exact thread
/// check's), so no kind of checkpoint goes without a cancelled run. Their snapshots and their
/// players are cancelled like any other program's.
const ONCE: [&str; 5] = [
    "17-hemisphere-r25",
    "31-vcarve-sharp-drawing",
    "32-vcarve-flat-drawing",
    "43-thread-faces",
    "48-inlay-plug",
];

/// A thread mill's checkpoints, which no table corpus program but 43-thread-faces passes: the
/// M6×1 internal thread of `thread_mill.rs` (`common::thread`, at its suite's length
/// [`SHORT`]), bored by T1 and cut by T2 helix by helix, verified with its thread
/// (`verify_threads`). Uncancelled it passes; cancelled at each sampled checkpoint it is
/// `Cancelled`; past the last one it is the uncancelled report. Returns the checkpoints it
/// passed, by where they are.
fn thread_cancel() -> Sites {
    let (e, z0, turns) = correct_start_at(SHORT);
    let files = [
        file("bore", &bore_at(SHORT), Some(1)),
        file("thread", &thread_program(e, 1.0, z0, turns, &[]), Some(2)),
    ];
    let inp = m6_setup(SHORT);
    let spec = [m6_at(SHORT)];
    let run = |c: &Cancel| verify_threads(&files, &inp, None, &spec, c).map(|r| json(&r.0));
    let sites: Arc<Mutex<Sites>> = Arc::default();
    let seen = Arc::clone(&sites);
    let token = Cancel::with_probe(Arc::new(move |at| {
        seen.lock()
            .unwrap()
            .insert(format!("{}:{}", at.file(), at.line()));
    }));
    let want = run(&token).unwrap();
    let r = verify_threads(&files, &inp, None, &spec, &Cancel::never())
        .unwrap()
        .0;
    assert!(r.pass, "the thread: {:?}", blocks(&r));
    assert_eq!(json(&r), want, "the thread: uncancelled");
    let n = token.checks();
    assert!(n > 0, "the thread: no checkpoint");
    // The runs are independent, so they run side by side.
    std::thread::scope(|s| {
        for k in sample(n, CORPUS) {
            s.spawn(move || {
                assert_eq!(
                    run(&Cancel::after(k)).err(),
                    Some(Cancelled),
                    "the thread: checkpoint {k} of {n}"
                );
            });
        }
        assert_eq!(
            run(&Cancel::after(n)).ok(),
            Some(want),
            "the thread: past the last checkpoint"
        );
    });
    sites.lock().unwrap().clone()
}

/// One corpus program: its verification uncancelled and, but for [`ONCE`], cancelled at its
/// checkpoints; its snapshots and its player cancelled at theirs. Returns the checkpoints the
/// verification passed, by where they are, and whether it was cancelled at them. The three
/// parts are independent, so they run side by side.
fn cancel_on(job: &CorpusJob) -> (Sites, bool) {
    let (name, files) = (&job.name, &job.files);
    let mut inp = job.input.clone();
    // 0.25 mm cells: where a run stops does not depend on the cell size.
    inp.resolution.cell = 0.25;
    let inp = &inp;
    let once = ONCE.contains(&name.as_str());
    std::thread::scope(|s| {
        s.spawn(|| snapshots_cancel(name, files, inp, &spread(files, 4), CORPUS));
        s.spawn(|| {
            let last = files.len() - 1;
            let end = SnapshotAt {
                file: last,
                line: lines_of(&files[last]) + 1,
            };
            let a = SnapshotAt {
                file: 0,
                line: lines_of(&files[0]) / 3,
            };
            player_cancel(name, files, inp, a, end, Some(CORPUS));
        });
        if once {
            return (uncancelled(name, files, inp).2, false);
        }
        let (n, sites) = verify_checkpoints(name, files, inp);
        // The last checkpoint is `verify_checkpoints`' own run.
        for k in sample(n, CORPUS).into_iter().filter(|&k| k + 1 < n) {
            s.spawn(move || {
                assert_eq!(
                    verify_sequence_cancellable(files, inp, &Cancel::after(k)).err(),
                    Some(Cancelled),
                    "{name}: checkpoint {k} of {n}"
                );
            });
        }
        (sites, true)
    })
}

/// Every corpus program on a table setup. The programs are independent of one another, and a
/// run of the oracle passes the same checkpoints on any number of threads
/// (`pathcraft_oracle::par`), so one worker per core takes the next program. Rotary setups are
/// outside this test (the corpus helper builds no input for them, `corpus/mod.rs`): the parts
/// it leaves out are those of `corpus::ROTARY_PARTS`, which `check_rotary_parts` holds to the
/// corpus. [`cancelling_the_oracle_on_a_rotary_setup`]
/// cancels a hand-written rotary setup.
#[test]
fn cancelling_the_oracle_on_every_corpus_program() {
    let jobs = corpus_jobs();
    check_rotary_parts();
    assert!(jobs.len() >= 20, "{} corpus jobs", jobs.len());
    for name in ONCE {
        assert!(
            jobs.iter().any(|j| j.name == name) || !repo().join("corpus").join(name).exists(),
            "{name}: no such job"
        );
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = AtomicUsize::new(0);
    // A worker that panics (a failed check, named by its program) fails the test when its
    // scope ends.
    // The thread program runs beside the workers.
    let (done, thread): (Vec<(&str, Sites, bool)>, Sites) = std::thread::scope(|s| {
        let thread = s.spawn(thread_cancel);
        let workers: Vec<_> = (0..workers.min(jobs.len()))
            .map(|_| {
                s.spawn(|| {
                    let mut done = Vec::new();
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (sites, cancelled) = cancel_on(job);
                        done.push((job.name.as_str(), sites, cancelled));
                    }
                    done
                })
            })
            .collect();
        let done = workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect();
        (done, thread.join().unwrap())
    });
    assert_eq!(done.len(), jobs.len());
    let cancelled: Sites = done
        .iter()
        .filter(|d| d.2)
        .flat_map(|d| d.1.iter().cloned())
        .chain(thread)
        .collect();
    for (name, sites, _) in done.iter().filter(|d| !d.2) {
        assert!(!sites.is_empty(), "{name}: no checkpoint");
        for at in sites {
            assert!(
                cancelled.contains(at),
                "{name}: no program cancelled at its checkpoints passes the one at {at}"
            );
        }
    }
}

/// The longest stretch between two checkpoints of a verification of each corpus program, at the
/// owner's resolution (run with `--ignored --nocapture`, in release): how long a cancel can wait.
/// The part is a box standing in for the corpus part, so the comparison's share is a guide.
/// Rotary setups are left out (the corpus helper builds no input for them): the parts of
/// `corpus::ROTARY_PARTS`, which `check_rotary_parts` holds to the corpus.
#[test]
#[ignore]
// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn cancel_latency_on_the_corpus() {
    check_rotary_parts();
    use std::time::Duration;
    use std::time::Instant;
    for CorpusJob {
        name,
        files,
        input: inp,
        ..
    } in corpus_jobs()
    {
        // (last checkpoint time, longest gap, where it ended)
        let state: Arc<Mutex<(Instant, Duration, String)>> =
            Arc::new(Mutex::new((Instant::now(), Duration::ZERO, String::new())));
        let s = Arc::clone(&state);
        let token = Cancel::with_probe(Arc::new(move |at| {
            let mut s = s.lock().unwrap();
            let now = Instant::now();
            let gap = now - s.0;
            if gap > s.1 {
                s.1 = gap;
                s.2 = format!("{}:{}", at.file(), at.line());
            }
            s.0 = now;
        }));
        state.lock().unwrap().0 = Instant::now();
        let t = Instant::now();
        verify_sequence_cancellable(&files, &inp, &token).unwrap();
        let s = state.lock().unwrap();
        println!(
            "{name}: {:?} in all, {} checkpoints, longest gap {:?} before {}",
            t.elapsed(),
            token.checks(),
            s.1,
            s.2
        );
    }
}

/// The tri-dexel snapshots of a rotary setup ([`snapshots_cancel`] on the heightmap): uncancelled
/// they are `tri_dexel_snapshots`' with a token that is never set, bit for bit; cancelled at
/// each sampled checkpoint they are `cancelled`; past the last one they are whole.
fn tri_snapshots_cancel(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    at: &[SnapshotAt],
    m: u64,
) {
    let bits = |t: Vec<Option<pathcraft_oracle::tridexel::TriDexel>>| -> Vec<_> {
        t.iter().map(|t| tri_bits(t.as_ref())).collect()
    };
    let want = bits(tri_dexel_snapshots(files, inp, at, &Cancel::never()).unwrap());
    assert!(
        want.iter().all(Option::is_some),
        "{what}: a tri-dexel stock"
    );
    let token = Cancel::new();
    let got = bits(tri_dexel_snapshots(files, inp, at, &token).unwrap());
    assert!(got == want, "{what}: uncancelled tri-dexel snapshots");
    let n = token.checks();
    assert!(n > 0, "{what}: no checkpoint");
    for k in sample(n, m) {
        let e = tri_dexel_snapshots(files, inp, at, &Cancel::after(k)).unwrap_err();
        assert_eq!(e.code, code::CANCELLED, "{what}: checkpoint {k} of {n}");
    }
    assert!(tri_dexel_snapshots(files, inp, at, &Cancel::after(n)).is_ok());
}

/// A rotary setup's player advanced from `from` to `to` with a token set at sampled checkpoints
/// ([`player_cancel`] on the heightmap): stopped or not, its tri-dexel stock is the one
/// `tri_dexel_snapshots` gives where it stands, and advanced on it gets `to`'s.
fn tri_player_cancel(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    from: SnapshotAt,
    to: SnapshotAt,
    m: u64,
) {
    let at = |p: SnapshotAt| {
        tri_bits(tri_dexel_snapshots(files, inp, &[p], &Cancel::never()).unwrap()[0].as_ref())
    };
    let mut base = StockPlayer::new(files, inp);
    base.advance_to(from).unwrap();
    let want_to = at(to);
    assert!(want_to.is_some(), "{what}: a tri-dexel stock");
    let token = Cancel::new();
    let mut p = base.clone();
    p.advance_to_cancellable(to, &token).unwrap();
    assert!(tri_bits(p.tri_dexel()) == want_to, "{what}: uncancelled");
    let n = token.checks();
    let mut stops = 0;
    for k in sample(n, m) {
        let mut p = base.clone();
        match p.advance_to_cancellable(to, &Cancel::after(k)) {
            Ok(()) => assert_eq!(p.position(), to, "{what}: checkpoint {k}"),
            Err(e) => {
                assert_eq!(e.code, code::CANCELLED, "{what}: checkpoint {k}");
                let here = p.position();
                assert!(
                    from <= here && here < to,
                    "{what}: checkpoint {k} stopped at {here:?}"
                );
                stops += 1;
            }
        }
        let here = p.position();
        assert!(
            tri_bits(p.tri_dexel()) == at(here),
            "{what}: checkpoint {k}: the stock at {here:?} is not tri_dexel_snapshots'"
        );
        p.advance_to(to).unwrap();
        assert!(
            tri_bits(p.tri_dexel()) == want_to,
            "{what}: checkpoint {k}, resumed"
        );
    }
    assert!(stops > 0, "{what}: no checkpoint stopped the player");
}

/// A rotary setup cancelled as a corpus program is ([`cancel_on`]), on its tri-dexel stock: the
/// bar of `rotary_judging.rs` (`rotary_bar`) faced at A = 0, 90, 180 and 270, each face a zigzag
/// at Z8 across it. Its verification stops at each sampled checkpoint; its tri-dexel snapshots
/// and its player stop at theirs and hold the stock `tri_dexel_snapshots` gives where they stand.
#[test]
fn cancelling_the_oracle_on_a_rotary_setup() {
    let mut body: Vec<String> = Vec::new();
    for a in [0.0, 90.0, 180.0, 270.0] {
        body.push(format!("G0 A{}", f(a)));
        body.push("G0 X-5 Y-13".to_owned());
        body.push("G1 Z8 F300".to_owned());
        let mut y = -13.0;
        let mut right = true;
        while y <= 13.0 + 1e-9 {
            body.push(format!(
                "G1 X{} Y{} F1000",
                if right { 45 } else { -5 },
                f(y)
            ));
            right = !right;
            y += 4.0;
            if y <= 13.0 + 1e-9 {
                body.push(format!("G1 Y{}", f(y)));
            }
        }
        body.push("G0 Z30".to_owned());
    }
    let mut lines: Vec<String> = [
        "(PathCraft rotary cancel test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A0",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    lines.extend(body);
    lines.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    let files = vec![file("rotary", &lines, None)];
    let inp = rotary_bar();
    let r = pathcraft_oracle::verify_sequence(&files, &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let what = "rotary bar";
    // Its verification, cancelled at sampled checkpoints.
    let (n, sites) = verify_checkpoints(what, &files, &inp);
    assert!(!sites.is_empty());
    for k in sample(n, CORPUS).into_iter().filter(|&k| k + 1 < n) {
        assert_eq!(
            verify_sequence_cancellable(&files, &inp, &Cancel::after(k)).err(),
            Some(Cancelled),
            "{what}: checkpoint {k} of {n}"
        );
    }
    // Its tri-dexel snapshots and its player.
    let end = SnapshotAt {
        file: 0,
        line: lines_of(&files[0]) + 1,
    };
    tri_snapshots_cancel(what, &files, &inp, &spread(&files, 4), BY_HAND);
    let a = SnapshotAt {
        file: 0,
        line: lines_of(&files[0]) / 3,
    };
    tri_player_cancel(what, &files, &inp, a, end, BY_HAND);
}
