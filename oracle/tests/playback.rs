//! Simulation playback (`StockPlayer`): advanced forward in any steps, its stock is bit for bit
//! the stock `stock_snapshots` returns at the same point. Checked at every line of hand-written
//! programs (facing, arcs and helices, a split job, checks that fire, a reading error part-way,
//! `%` markers) and at many points of every corpus program in `tests/golden`, in small steps
//! and in big ones, from clones kept as keyframes. `take_changed` holds every changed cell.
//! A cutter program changes the stock; a laser program (oracle.md §2b: a laser removes nothing
//! the oracle models) leaves it bit for bit as it was, with `take_changed` empty at every point.

mod common;
mod corpus;
use common::*;
use corpus::*;
use pathcraft_oracle::MAX_SNAPSHOT_CELLS;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::CellRect;
use pathcraft_oracle::heightmap::Grid;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::stock_snapshots;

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

/// The cells of `b` that differ from `a` (height or blame), as a bounding rectangle.
fn diff_rect(a: &Heightmap, b: &Heightmap) -> Option<CellRect> {
    let g = a.grid;
    let mut r: Option<CellRect> = None;
    for j in 0..g.ny {
        for i in 0..g.nx {
            let (za, ta) = a.cell(i, j).unwrap();
            let (zb, tb) = b.cell(i, j).unwrap();
            if za.to_bits() != zb.to_bits() || ta != tb {
                let c = CellRect::cell(i, j);
                r = Some(r.map_or(c, |r| r.union(c)));
            }
        }
    }
    r
}

/// Checks the player against `stock_snapshots` at `at` (in order): stepped through every line
/// of every file, jumping from point to point, and from a keyframe clone. `check_changed`:
/// at each point, the rectangle `take_changed` gives is exactly the box of the changed cells
/// (it may be wider only where a file's stock is put back, which the caller then disables).
/// Returns the number of points compared.
fn agrees(what: &str, files: &[ProgramFile], inp: &VerifyInput, at: &[SnapshotAt]) -> usize {
    agrees_with(what, files, inp, at, true, Stock::Cut)
}

/// What a program does to the stock over the points compared.
#[derive(Clone, Copy, PartialEq)]
enum Stock {
    /// Something is cut, so the comparisons are not of untouched stock only.
    Cut,
    /// Nothing is: at every point the stock is bit for bit the stock before the program, and
    /// `take_changed` is empty (a laser program).
    Untouched,
}

fn agrees_with(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    at: &[SnapshotAt],
    exact_changed: bool,
    expect: Stock,
) -> usize {
    // In as few calls as its cell cap allows.
    let cells = StockPlayer::new(files, inp)
        .stock()
        .map_or(1, |h| h.grid.cells() as u64);
    let per_call = (MAX_SNAPSHOT_CELLS / cells).max(1) as usize;
    let want: Vec<_> = at
        .chunks(per_call)
        .flat_map(|c| stock_snapshots(files, inp, c).unwrap())
        .map(|h| bytes(h.as_ref()))
        .collect();

    // Big steps: point to point.
    let mut big = StockPlayer::new(files, inp);
    let mut prev = big.stock().cloned();
    for (k, (&a, w)) in at.iter().zip(&want).enumerate() {
        big.take_changed();
        big.advance_to(a).unwrap();
        assert_eq!(big.position(), a);
        assert!(
            bytes(big.stock()) == *w,
            "{what}: big steps, file {} line {} differs from stock_snapshots",
            a.file,
            a.line
        );
        let changed = big.take_changed();
        if let (Some(p), Some(now)) = (&prev, big.stock()) {
            let d = diff_rect(p, now);
            match (d, changed) {
                (None, _) if !exact_changed => {}
                (Some(d), Some(c)) if !exact_changed => assert!(
                    c.i0 <= d.i0 && c.j0 <= d.j0 && c.i1 >= d.i1 && c.j1 >= d.j1,
                    "{what}: point {k}: changed {c:?} does not hold the changed cells {d:?}"
                ),
                (d, c) => assert_eq!(
                    c, d,
                    "{what}: point {k} (file {} line {}): take_changed against the changed cells",
                    a.file, a.line
                ),
            }
        }
        prev = big.stock().cloned();
    }

    // Small steps: every line of every file, compared where a point is.
    let mut small = StockPlayer::new(files, inp);
    let mut next = 0usize;
    let mut keyframe: Option<StockPlayer> = None;
    'files: for (fi, f) in files.iter().enumerate() {
        for line in 0..=lines_of(f) + 2 {
            let p = SnapshotAt { file: fi, line };
            if p < small.position() {
                continue;
            }
            small.advance_to(p).unwrap();
            while let Some(&a) = at.get(next).filter(|&&a| a <= p) {
                if a == p {
                    assert!(
                        bytes(small.stock()) == want[next],
                        "{what}: small steps, file {fi} line {line} differs from stock_snapshots"
                    );
                    if next == at.len() / 2 {
                        keyframe = Some(small.clone());
                    }
                }
                next += 1;
            }
            if next >= at.len() {
                break 'files;
            }
        }
    }
    // The points past the files' ends (if any) from the small-step player too.
    for (&a, w) in at.iter().zip(&want).skip(next) {
        small.advance_to(a).unwrap();
        assert!(
            bytes(small.stock()) == *w,
            "{what}: small steps, past the end"
        );
    }

    // A keyframe clone, advanced through the later points: the same stocks; the keyframe itself
    // is unaffected.
    if let Some(kf) = keyframe {
        let from = kf.position();
        let kept = bytes(kf.stock());
        let mut c = kf.clone();
        for (&a, w) in at.iter().zip(&want).filter(|(a, _)| **a >= from) {
            c.advance_to(a).unwrap();
            assert!(bytes(c.stock()) == *w, "{what}: from a keyframe, {a:?}");
        }
        assert_eq!(kf.position(), from);
        assert!(bytes(kf.stock()) == kept, "{what}: the keyframe changed");
    }
    match expect {
        Stock::Cut => assert!(
            want.iter().any(|w| Some(w) != want.first()),
            "{what}: the stock never changed"
        ),
        Stock::Untouched => {
            let before = bytes(StockPlayer::new(files, inp).stock());
            assert!(before.is_some(), "{what}: no stock model to compare");
            for (&a, w) in at.iter().zip(&want) {
                assert!(
                    *w == before,
                    "{what}: file {} line {}: the stock changed, a laser removes none",
                    a.file,
                    a.line
                );
            }
            // Every line, in one go: still untouched, and no changed cell.
            let mut p = StockPlayer::new(files, inp);
            for a in every_line(files) {
                p.advance_to(a).unwrap();
                assert!(
                    p.take_changed().is_none(),
                    "{what}: file {} line {}: changed cells",
                    a.file,
                    a.line
                );
            }
            assert!(bytes(p.stock()) == before, "{what}: the stock at the end");
        }
    }
    at.len()
}

/// Every line of every file, and past the end.
fn every_line(files: &[ProgramFile]) -> Vec<SnapshotAt> {
    let mut at = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        at.extend((0..=lines_of(f) + 2).map(|line| SnapshotAt { file: fi, line }));
    }
    at
}

fn plate() -> VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    )
}

fn helix_pocket() -> Vec<String> {
    program(&[
        "G0 X20 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
        "G1 X27 F800".to_owned(),
        "G3 X27 Y20 Z-2 I-7 J0 F800".to_owned(),
        "G3 X27 Y20 I-7 J0".to_owned(),
        "G1 X22".to_owned(),
        "G3 X22 Y20 I-2 J0".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

#[test]
fn playback_matches_snapshots_at_every_line_of_facing_arcs_and_a_split_job() {
    let inp = plate();
    let face = [file(
        "face",
        &program(&facing(-4.0, 44.0, 0.0, 40.0, -1.0, 4.0)),
        None,
    )];
    let mut n = agrees("facing", &face, &inp, &every_line(&face));
    let pocket = [file("pocket", &helix_pocket(), None)];
    n += agrees("helix pocket", &pocket, &inp, &every_line(&pocket));

    let mut two = inp.clone();
    two.tools.insert(2, flat_tool(2, 3.0));
    let slot = program(&[
        "G0 X5 Y30".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-3 F300".to_owned(),
        "G1 X35 F800".to_owned(),
        "G1 Y35".to_owned(),
        "G2 X30 Y38 I-3 J2".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let split = [
        file(
            "T1",
            &program(&facing(-4.0, 44.0, 0.0, 40.0, -1.0, 4.0)),
            Some(1),
        ),
        file("T2", &slot, Some(2)),
    ];
    n += agrees("split job", &split, &two, &every_line(&split));
    assert!(n > 100, "{n} points compared");
}

#[test]
fn playback_matches_snapshots_where_checks_fire_reading_fails_and_percent_is_open() {
    let inp = plate();
    let bad = [file(
        "bad",
        &program(&[
            "G0 X20 Y20".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-7 F300".to_owned(),
            "G1 X30 F800".to_owned(),
            "G0 X10".to_owned(),
            "G0 Z5".to_owned(),
        ]),
        None,
    )];
    agrees("checks fire", &bad, &inp, &every_line(&bad));

    // A word without a value part-way: the points from there on show the stock from before
    // the file, which the player puts back (so the changed rectangle may be wider there).
    // Late (after the helix cut, so the player puts the stock back) and early (before any cut).
    let mut late = helix_pocket();
    late.insert(13, "G1 X".to_owned());
    let mut early = helix_pocket();
    early.insert(9, "G1 X".to_owned());
    let one = [file("late", &late, None)];
    agrees_with(
        "read error",
        &one,
        &inp,
        &every_line(&one),
        false,
        Stock::Cut,
    );
    let mut p = StockPlayer::new(&one, &inp);
    let start = bytes(p.stock());
    p.advance_to(SnapshotAt { file: 0, line: 13 }).unwrap();
    assert!(bytes(p.stock()) != start, "cut before the error");
    p.take_changed();
    p.advance_to(SnapshotAt { file: 0, line: 14 }).unwrap();
    assert!(bytes(p.stock()) == start, "the stock from before the file");
    assert!(p.take_changed().is_some(), "putting it back changes cells");
    for (what, b) in [("late", &late), ("early", &early)] {
        let three = [
            file("a", &helix_pocket(), None),
            file(what, b, None),
            file("c", &helix_pocket(), None),
        ];
        agrees_with(
            &format!("read error {what}, middle file"),
            &three,
            &inp,
            &every_line(&three),
            false,
            Stock::Cut,
        );
    }

    // `%` markers: the points between them show the stock from before the file.
    let mut marked = vec!["%".to_owned()];
    marked.extend(helix_pocket());
    marked.push("%".to_owned());
    let m = [file("m", &marked, None), file("p", &helix_pocket(), None)];
    agrees("% markers", &m, &inp, &every_line(&m));
    // An opening `%` never closed: the whole file shows the stock from before it.
    let open = [
        file("p", &helix_pocket(), None),
        file("open", &marked[..marked.len() - 1], None),
    ];
    agrees("unclosed %", &open, &inp, &every_line(&open));
}

#[test]
fn playback_is_forward_only_and_names_a_file() {
    let inp = plate();
    let files = [file("pocket", &helix_pocket(), None)];
    let mut p = StockPlayer::new(&files, &inp);
    assert_eq!(p.position(), SnapshotAt { file: 0, line: 0 });
    assert!(p.take_changed().is_none());
    p.advance_to(SnapshotAt { file: 0, line: 12 }).unwrap();
    assert!(p.take_changed().is_some(), "the helix cut");
    assert!(p.take_changed().is_none(), "taken");
    let before = bytes(p.stock());
    let e = p.advance_to(SnapshotAt { file: 0, line: 11 }).unwrap_err();
    assert_eq!(e.code, pathcraft_oracle::code::INVALID_INPUT);
    let e = p.advance_to(SnapshotAt { file: 1, line: 0 }).unwrap_err();
    assert_eq!(e.code, pathcraft_oracle::code::INVALID_INPUT);
    assert_eq!(p.position(), SnapshotAt { file: 0, line: 12 });
    assert!(bytes(p.stock()) == before);
    // The same point again changes nothing.
    p.advance_to(SnapshotAt { file: 0, line: 12 }).unwrap();
    assert!(p.take_changed().is_none());

    // No stock model (cylindrical stock): no stock, as stock_snapshots, and it still moves.
    let mut cyl = inp.clone();
    cyl.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: pathcraft_geom::UnitVec3::new(v(1.0, 0.0, 0.0)).unwrap(),
        radius: 10.0,
        length: 40.0,
    };
    let mut p = StockPlayer::new(&files, &cyl);
    assert!(p.stock().is_none());
    p.advance_to(SnapshotAt { file: 0, line: 99 }).unwrap();
    assert!(p.stock().is_none());
    assert!(p.take_changed().is_none());
}

#[test]
fn a_player_can_move_to_a_worker_thread() {
    fn send<T: Send + Sync>() {}
    send::<StockPlayer>();
}

/// The stock test of a laser program: it burns (the beam comes on with power), and the player
/// follows `stock_snapshots` with the stock untouched throughout.
fn laser_agrees(what: &str, files: &[ProgramFile], inp: &VerifyInput, at: &[SnapshotAt]) {
    let burns = files.iter().any(|f| {
        String::from_utf8_lossy(&f.text)
            .lines()
            .any(|l| l.split_whitespace().any(|w| w == "M3" || w == "M4"))
    });
    assert!(
        burns,
        "{what}: a laser job whose program never turns the beam on"
    );
    agrees_with(what, files, inp, at, true, Stock::Untouched);
}

/// Every corpus program on a table setup. Rotary setups are outside this test (the corpus
/// helper builds no input for them, `corpus/mod.rs`): the parts it leaves out are
/// `corpus::ROTARY_PARTS`, 49-hex-bar and 51-stepped-bar, which `check_rotary_parts` holds to
/// the corpus. `rotary_playback.rs` plays a hand-written rotary setup back.
#[test]
fn playback_matches_snapshots_on_every_corpus_program() {
    check_rotary_parts();
    let (mut cutters, mut lasers) = (0, 0);
    for CorpusJob {
        name,
        files,
        input: mut inp,
        laser,
    } in corpus_jobs()
    {
        // 0.1 mm cells keep the test to seconds; how the player follows `stock_snapshots`
        // does not depend on the cell size (the hand-written programs above use the owner's).
        inp.resolution.cell = 0.1;
        let at = spread(&files, 12);
        if laser {
            laser_agrees(&name, &files, &inp, &at);
            lasers += 1;
        } else {
            agrees(&name, &files, &inp, &at);
            cutters += 1;
        }
    }
    assert!(
        cutters >= 20,
        "{cutters} cutter corpus jobs ({lasers} laser)"
    );
}

/// A laser program read by the player: the stock stays as it was at every line, even where
/// the focus goes below the stock's top; the same program's moves with a cutter loaded cut.
#[test]
fn a_laser_program_leaves_the_stock_untouched() {
    let mut inp = plate();
    inp.tools.clear();
    let burn = program(&[
        "M4 S0".to_owned(),
        "G0 X5 Y20".to_owned(),
        "G0 Z0".to_owned(),
        "G1 X35 F1500 S800".to_owned(),
        "G1 Z-1 S0".to_owned(),
        "G1 X5 S800".to_owned(),
        "G1 Z-2 S0".to_owned(),
        "G1 X35 S800".to_owned(),
        "S0".to_owned(),
        "G0 Z5".to_owned(),
        "M5".to_owned(),
    ]);
    let files = [file("laser", &burn, None)];
    laser_agrees("laser", &files, &inp, &every_line(&files));

    // The same moves with a cutter loaded cut, so the stock above is untouched because a laser
    // removes nothing, not because the moves miss it.
    let mut cutter = plate();
    cutter.tools.insert(1, flat_tool(1, 6.0));
    let at = every_line(&files);
    let snaps = stock_snapshots(&files, &cutter, &at).unwrap();
    assert!(
        snaps
            .iter()
            .any(|h| bytes(h.as_ref()) != bytes(snaps[0].as_ref())),
        "the same moves with a cutter cut nothing"
    );
}

/// Timing on the program the owner found playback stalling on (run with `--ignored
/// --nocapture`, in release): one `stock_snapshots` call at the end of the program against
/// advancing a player there step by step.
#[test]
#[ignore]
// A measurement printed for people, never an output path (architecture §10).
#[allow(clippy::disallowed_methods)]
fn playback_timing_on_the_hemisphere() {
    let name = "17-hemisphere-r25";
    let files = corpus_files(&repo().join("tests/golden").join(name));
    let inp = corpus_input(&repo().join("corpus").join(name).join("job.json"), 0);
    let lines = lines_of(&files[0]);
    let end = SnapshotAt {
        file: 0,
        line: lines,
    };
    let t = std::time::Instant::now();
    let want = stock_snapshots(&files, &inp, &[end]).unwrap();
    println!("stock_snapshots at line {lines}: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let mut p = StockPlayer::new(&files, &inp);
    println!("new: {:?}", t.elapsed());
    let mut worst = std::time::Duration::ZERO;
    let mut worst_line = 0;
    let t = std::time::Instant::now();
    for step in (0..=lines).step_by(10) {
        let s = std::time::Instant::now();
        p.advance_to(SnapshotAt {
            file: 0,
            line: step,
        })
        .unwrap();
        p.take_changed();
        let e = s.elapsed();
        if e > worst {
            worst = e;
            worst_line = step;
        }
    }
    p.advance_to(end).unwrap();
    println!(
        "player in steps of 10 lines: {:?} in all, slowest step {worst:?} (to line {worst_line})",
        t.elapsed()
    );
    let s = std::time::Instant::now();
    let kf = p.clone();
    println!("clone (keyframe): {:?}", s.elapsed());
    drop(kf);
    assert!(bytes(p.stock()) == bytes(want[0].as_ref()));
}
