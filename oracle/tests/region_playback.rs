//! Snapshots and playback of the thread region's tri-dexel stock (M5.48; oracle.md §2 step 3,
//! "Snapshots" and "Playback"): `region_snapshots` and `StockPlayer::region` give, at every
//! line, bit for bit the region's stock of a run of the sequence cut off after that line. Each
//! point is compared with a pass of its own (whose tiles replay the log from its start) and with
//! the player stepped line by line, point to point and from a keyframe, on a bored hole threaded
//! by a thread mill, on two threads whose second file makes the region grow, and on a thread
//! file that stops reading.

mod common;
use common::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RegionStock;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::region_snapshots;
use pathcraft_oracle::stock_snapshots;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// The plate's thickness (mm), top at z = 0.
const DEPTH: f64 = 2.0;

/// The holes' centres.
const A: (f64, f64) = (5.0, 10.0);
const B: (f64, f64) = (15.0, 10.0);

/// Every column's interval ends, bit for bit.
type Bits = Vec<((i64, i64), Vec<(u64, u64)>)>;

fn bits(r: Option<&RegionStock>) -> Option<(Option<String>, Bits)> {
    let r = r?;
    let cols = r
        .columns()
        .map(|(k, iv)| {
            (
                k,
                iv.iter()
                    .map(|&(a, b)| (a.to_bits(), b.to_bits()))
                    .collect(),
            )
        })
        .collect();
    Some((r.unsupported().map(str::to_owned), cols))
}

fn thread_mill(number: u32) -> Tool {
    Tool {
        number,
        name: format!("thread mill T{number}"),
        cutter: Cutter::ThreadMill {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
            neck_len: 15.0,
        },
        measured_d: None,
        flute_length: 1.0,
        shank_d: 4.0,
        stickout: 30.0,
        gauge_length: 50.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// A 20 × 20 plate `DEPTH` thick; T1 a 2 mm flat end mill, T2 the thread mill. The part is the
/// plate itself: snapshots judge nothing, so the holes need not be in it.
fn setup() -> VerifyInput {
    let mut inp = input(
        box_mesh(Vec3::new(0.0, 0.0, -DEPTH), Vec3::new(20.0, 20.0, 0.0)),
        Vec3::new(0.0, 0.0, -DEPTH),
        Vec3::new(20.0, 20.0, 0.0),
    );
    let mut t1 = flat_tool(1, 2.0);
    t1.flute_length = 15.0;
    t1.shank_d = 2.0;
    inp.tools.insert(1, t1);
    inp.tools.insert(2, thread_mill(2));
    inp
}

/// T1's file: at each hole a plunge through the plate and one circle of radius 1.46 mm.
fn bore(holes: &[(f64, f64)]) -> Vec<String> {
    let r = 1.46;
    let mut b = Vec::new();
    for &(x, y) in holes {
        b.extend([
            format!("G0 X{} Y{}", f(x), f(y)),
            "G0 Z1".to_string(),
            format!("G1 Z{} F300", f(-DEPTH - 0.5)),
            format!("G1 X{} F300", f(x + r)),
            format!("G3 X{} Y{} I{} J0", f(x + r), f(y), f(-r)),
            format!("G1 X{}", f(x)),
            "G0 Z5".to_string(),
        ]);
    }
    program(&b)
}

/// T2's file at the hole `(x, y)`: in below the plate to the helix radius 1.4 mm, three turns
/// of 1 mm lead up, out to the centre. `bad`: a line the reader refuses after the second turn.
fn thread(x: f64, y: f64, bad: bool) -> Vec<String> {
    let e = 1.4;
    let mut z = -DEPTH - 0.9;
    let mut b = vec![
        format!("G0 X{} Y{}", f(x), f(y)),
        format!("G0 Z{}", f(z + 1.0)),
        format!("G1 Z{} F300", f(z)),
        format!("G1 X{} F300", f(x + e)),
    ];
    for turn in 0..3 {
        z += 1.0;
        b.push(format!(
            "G3 X{} Y{} Z{} I{} J0",
            f(x + e),
            f(y),
            f(z),
            f(-e)
        ));
        if bad && turn == 1 {
            b.push("G1 X Y".to_string());
        }
    }
    b.push(format!("G1 X{}", f(x)));
    b.push("G0 Z5".to_string());
    program(&b)
}

fn file(name: &str, lines: &[String], tool: u32) -> ProgramFile {
    ProgramFile {
        name: name.into(),
        text: text(lines),
        tool: Some(tool),
    }
}

/// Every line of every file, and the point past each file's end.
fn every_line(files: &[ProgramFile]) -> Vec<SnapshotAt> {
    let mut at = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let n = f.text.split(|&b| b == b'\n').count();
        at.extend((0..=n).map(|line| SnapshotAt { file: fi, line }));
        at.push(SnapshotAt {
            file: fi,
            line: usize::MAX,
        });
    }
    at
}

/// Checks `region_snapshots` and the player at every point of `at` against a pass of the
/// point's own, and returns those, bit for bit.
fn agrees(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
) -> Vec<Option<(Option<String>, Bits)>> {
    let at = every_line(files);
    let never = Cancel::never();
    // Each point alone: its pass builds the region's tiles from the log's start.
    let alone: Vec<_> = at
        .iter()
        .map(|&a| {
            let r = region_snapshots(files, inp, &[a], &never).unwrap();
            bits(r.first().and_then(|r| r.as_ref()))
        })
        .collect();
    // All points in one pass: its tiles step forward from point to point.
    let one: Vec<_> = region_snapshots(files, inp, &at, &never)
        .unwrap()
        .iter()
        .map(|r| bits(r.as_ref()))
        .collect();
    for (k, a) in at.iter().enumerate() {
        assert!(
            one.get(k) == alone.get(k),
            "{what}: one pass and the point's own differ at file {} line {}",
            a.file,
            a.line
        );
    }
    // The player, line by line, and from a keyframe taken half way.
    let mut p = StockPlayer::new(files, inp);
    let mut key = None;
    for (k, &a) in at.iter().enumerate() {
        p.advance_to(a).unwrap();
        let r = p.region(&never).unwrap();
        assert!(
            bits(r.as_ref()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
            "{what}: the player differs at file {} line {}",
            a.file,
            a.line
        );
        if k == at.len() / 2 {
            key = Some((k, p.clone()));
        }
    }
    let (k0, mut kp) = key.expect("a keyframe");
    for (k, &a) in at.iter().enumerate().skip(k0 + 1).step_by(3) {
        kp.advance_to(a).unwrap();
        let r = kp.region(&never).unwrap();
        assert!(
            bits(r.as_ref()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
            "{what}: the keyframe differs at file {} line {}",
            a.file,
            a.line
        );
    }
    // Point to point, skipping lines: the region's columns come out the same.
    let mut q = StockPlayer::new(files, inp);
    for (k, &a) in at.iter().enumerate().step_by(5) {
        q.advance_to(a).unwrap();
        let r = q.region(&never).unwrap();
        assert!(
            bits(r.as_ref()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
            "{what}: point to point differs at file {} line {}",
            a.file,
            a.line
        );
    }
    alone
}

/// The column nearest `(x, y)`.
fn column_at(r: &RegionStock, x: f64, y: f64) -> Option<Vec<(f64, f64)>> {
    let c = r.cell();
    r.column((x / c).floor() as i64, (y / c).floor() as i64)
        .map(<[(f64, f64)]>::to_vec)
}

#[test]
fn a_milled_thread_shows_in_the_snapshots_at_every_line() {
    let inp = setup();
    let files = [
        file("bore", &bore(&[A]), 1),
        file("thread", &thread(A.0, A.1, false), 2),
    ];
    let got = agrees("one thread", &files, &inp);
    // No region before the thread mill's first feed move, one after.
    assert!(
        got.first().is_some_and(Option::is_none),
        "no region before any move"
    );
    assert!(
        got.last().is_some_and(Option::is_some),
        "a region after the thread"
    );
    let end = SnapshotAt {
        file: 1,
        line: usize::MAX,
    };
    let r = region_snapshots(&files, &inp, &[end], &Cancel::never()).unwrap();
    let r = r
        .first()
        .and_then(|r| r.as_ref())
        .expect("the region's stock");
    assert!(r.unsupported().is_none(), "{:?}", r.unsupported());
    // In the bore's wall, between the major and the minor radius: the groove leaves the column
    // in pieces, one a turn the teeth did not reach.
    let wall = column_at(r, A.0 + 2.7, A.1).expect("a column in the wall");
    assert!(wall.len() >= 2, "the groove splits the column: {wall:?}");
    // Inside the bore the column is empty (the end mill took it); beyond the shank's reach
    // there is no region column.
    assert_eq!(column_at(r, A.0 + 0.2, A.1), Some(vec![]));
    assert_eq!(column_at(r, A.0 + 6.0, A.1), None);
    // The heightmap is untouched by the thread mill: the same with or without its file.
    let hm_with = stock_snapshots(&files, &inp, &[end]).unwrap();
    let hm_without = stock_snapshots(
        &files[..1],
        &inp,
        &[SnapshotAt {
            file: 0,
            line: usize::MAX,
        }],
    )
    .unwrap();
    let cells = |h: &[Option<Heightmap>]| {
        let h = h.first().and_then(|h| h.as_ref()).expect("a heightmap");
        let g = h.grid;
        (0..g.ny)
            .flat_map(|j| (0..g.nx).map(move |i| (i, j)))
            .map(|(i, j)| h.cell(i, j).map(|(z, t)| (z.to_bits(), t)))
            .collect::<Vec<_>>()
    };
    assert!(
        cells(&hm_with) == cells(&hm_without),
        "a thread mill never cuts the heightmap"
    );
}

#[test]
fn the_region_grows_with_a_second_thread_and_a_file_that_stops_reading_puts_it_back() {
    let inp = setup();
    let files = [
        file("bore", &bore(&[A, B]), 1),
        file("thread a", &thread(A.0, A.1, false), 2),
        file("thread b", &thread(B.0, B.1, true), 2),
    ];
    let got = agrees("two threads", &files, &inp);
    let at = every_line(&files);
    let after_a = at
        .iter()
        .position(|a| a.file == 1 && a.line == usize::MAX)
        .and_then(|k| got.get(k).cloned().flatten())
        .expect("the region after the first thread");
    let end = got
        .last()
        .cloned()
        .flatten()
        .expect("the region at the end");
    // The second file stops reading after its second turn, so every point of it, the end
    // included, has the stock from before it: the region of the first thread alone.
    assert_eq!(
        end, after_a,
        "a file that stops reading leaves the stock before it"
    );
    // Before its failing line, the second file's moves have grown the region by B's tiles.
    let mid = at
        .iter()
        .zip(&got)
        .filter(|(a, _)| a.file == 2 && a.line != usize::MAX)
        .filter_map(|(_, r)| r.as_ref())
        .map(|r| r.1.len())
        .max()
        .expect("points in the second file");
    assert!(
        mid > after_a.1.len(),
        "B's columns join the region: {mid} > {}",
        after_a.1.len()
    );
}

/// Every column that changes between two lines lies in the rectangle the player reports, also
/// where a file stops reading and the stock goes back (review of #599, B2: the second of two
/// thread files fails, and its columns go back).
#[test]
fn the_changed_rectangle_holds_every_changed_column() {
    changed_rectangles(&[
        file("bore", &bore(&[A]), 1),
        file("thread", &thread(A.0, A.1, false), 2),
    ]);
    changed_rectangles(&[
        file("bore", &bore(&[A, B]), 1),
        file("thread a", &thread(A.0, A.1, false), 2),
        file("thread b", &thread(B.0, B.1, true), 2),
    ]);
}

fn changed_rectangles(files: &[ProgramFile]) {
    let inp = setup();
    let never = Cancel::never();
    let mut p = StockPlayer::new(files, &inp);
    let mut prev: Option<RegionStock> = None;
    for a in every_line(files) {
        p.advance_to(a).unwrap();
        let now = p.region(&never).unwrap();
        let rect = p.take_changed_region();
        let empty = Vec::new();
        let cols = |r: &Option<RegionStock>| {
            r.as_ref()
                .map(|r| {
                    r.columns()
                        .map(|(k, v)| (k, v.to_vec()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let (old, new) = (cols(&prev), cols(&now));
        let old: std::collections::BTreeMap<_, _> = old.into_iter().collect();
        let new: std::collections::BTreeMap<_, _> = new.into_iter().collect();
        let keys: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
        for k in keys {
            let (o, n) = (old.get(&k).unwrap_or(&empty), new.get(&k).unwrap_or(&empty));
            if o != n {
                let r = rect.unwrap_or_else(|| {
                    panic!(
                        "file {} line {}: column {k:?} changed, no rectangle",
                        a.file, a.line
                    )
                });
                assert!(
                    (r.i0..r.i1).contains(&k.0) && (r.j0..r.j1).contains(&k.1),
                    "file {} line {}: column {k:?} changed outside {r:?}",
                    a.file,
                    a.line
                );
            }
        }
        prev = now;
    }
}

#[test]
fn a_cancelled_region_call_is_an_error_and_keeps_the_player_usable() {
    let inp = setup();
    let files = [
        file("bore", &bore(&[A]), 1),
        file("thread", &thread(A.0, A.1, false), 2),
    ];
    let end = SnapshotAt {
        file: 1,
        line: usize::MAX,
    };
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(end).unwrap();
    let set = Cancel::new();
    set.set();
    let e = p.region(&set).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    let e = region_snapshots(&files, &inp, &[end], &set).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    // Uncancelled, the same player gives the region's stock.
    let want = region_snapshots(&files, &inp, &[end], &Cancel::never()).unwrap();
    let got = p.region(&Cancel::never()).unwrap();
    assert!(bits(got.as_ref()) == bits(want.first().and_then(|r| r.as_ref())));
}

/// A cancelled region call drops the tiles it stepped (review of #599, B1): the call stops
/// inside the first thread-mill move, here a plunge into solid plate, so the tiles are no
/// replay prefix. The next uncancelled call gives the region's stock bit for bit, the plunge's
/// cut included.
#[test]
fn a_cancelled_region_call_inside_a_cutting_move_leaves_no_trace() {
    let inp = setup();
    let lines = program(&[
        "G0 X10 Y15".to_string(),
        "G0 Z1".to_string(),
        "G1 Z-1 F300".to_string(),
        "G1 X12 F300".to_string(),
        "G0 Z5".to_string(),
    ]);
    let files = [file("plunge", &lines, 2)];
    let end = SnapshotAt {
        file: 0,
        line: usize::MAX,
    };
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(end).unwrap();
    let set = Cancel::new();
    set.set();
    assert_eq!(p.region(&set).unwrap_err().code, code::CANCELLED);
    let want = region_snapshots(&files, &inp, &[end], &Cancel::never()).unwrap();
    let want = want.first().and_then(|r| r.as_ref());
    assert!(
        want.is_some_and(|r| r.columns().count() > 0),
        "the plunge cuts"
    );
    let got = p.region(&Cancel::never()).unwrap();
    assert!(bits(got.as_ref()) == bits(want));
    // Its changed rectangle covers every column it shows.
    let rect = p.take_changed_region().expect("a rectangle");
    for (k, _) in got.iter().flat_map(|r| r.columns()) {
        assert!((rect.i0..rect.i1).contains(&k.0) && (rect.j0..rect.j1).contains(&k.1));
    }
}

#[test]
fn a_program_without_a_thread_mill_has_no_region() {
    let inp = setup();
    let files = [file("bore", &bore(&[A]), 1)];
    let at = every_line(&files);
    let r = region_snapshots(&files, &inp, &at, &Cancel::never()).unwrap();
    assert!(r.iter().all(Option::is_none));
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(SnapshotAt {
        file: 0,
        line: usize::MAX,
    })
    .unwrap();
    assert!(p.region(&Cancel::never()).unwrap().is_none());
    assert!(p.take_changed_region().is_none());
}

/// Issue #44: `StockPlayer::memory_bytes` counts what a player holds in the caps' units. Before
/// any move it is the heightmap (8 bytes a cell); the moves add the region's log (every feed
/// move is logged, the thread mill's reaching tiles), and asking for the region adds the tiles
/// it keeps (4096 cells of 48 bytes each, and 16 per interval). A clone holds as much.
#[test]
fn memory_bytes_counts_the_heightmap_the_region_log_and_its_tiles() {
    let inp = setup();
    let files = [
        file("bore", &bore(&[A]), 1),
        file("thread", &thread(A.0, A.1, false), 2),
    ];
    let mut p = StockPlayer::new(&files, &inp);
    let hm = p.stock().expect("a heightmap").grid.cells() * 8;
    assert_eq!(p.memory_bytes(), hm);
    p.advance_to(SnapshotAt {
        file: 0,
        line: usize::MAX,
    })
    .unwrap();
    let bored = p.memory_bytes();
    assert!(bored > hm, "the bore's moves logged: {bored} against {hm}");
    p.advance_to(SnapshotAt {
        file: 1,
        line: usize::MAX,
    })
    .unwrap();
    let logged = p.memory_bytes();
    assert!(
        logged > bored,
        "the thread's moves logged: {logged} against {bored}"
    );
    let r = p.region(&Cancel::never()).unwrap().expect("a region");
    let tiles = p.memory_bytes() - logged;
    assert!(
        tiles >= 64 * 64 * 48 && tiles % (64 * 64 * 48) <= r.intervals() as usize * 16,
        "{tiles}"
    );
    assert_eq!(p.clone().memory_bytes(), p.memory_bytes());
}
