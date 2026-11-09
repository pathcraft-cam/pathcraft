//! Simulation playback (`StockPlayer`): advanced forward in any steps, its stock is bit for bit
//! the stock `stock_snapshots` returns at the same point. Checked at every line of hand-written
//! programs (facing, arcs and helices, a split job, checks that fire, a reading error part-way,
//! `%` markers) and at many points of every corpus program in `tests/golden`, in small steps
//! and in big ones, from clones kept as keyframes. `take_changed` holds every changed cell.

mod common;
use common::*;
use pathcraft_gcode::Profile;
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
use std::path::Path;
use std::path::PathBuf;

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

fn lines_of(f: &ProgramFile) -> usize {
    f.text.iter().filter(|&&c| c == b'\n').count()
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
    agrees_with(what, files, inp, at, true)
}

fn agrees_with(
    what: &str,
    files: &[ProgramFile],
    inp: &VerifyInput,
    at: &[SnapshotAt],
    exact_changed: bool,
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
    // Something was cut, so the comparisons are not of untouched stock only.
    assert!(
        want.iter().any(|w| Some(w) != want.first()),
        "{what}: the stock never changed"
    );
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
    agrees_with("read error", &one, &inp, &every_line(&one), false);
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

// Corpus programs ------------------------------------------------------------------------------

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn num(v: &serde_json::Value) -> f64 {
    v.as_f64().unwrap()
}

fn vec3(a: &serde_json::Value) -> pathcraft_geom::Vec3 {
    v(num(&a[0]), num(&a[1]), num(&a[2]))
}

/// The verify input of a corpus job, enough for its stock: its stock box in its WCS, its tools,
/// its controller's dialect. The part only bounds the triangle count, so a box stands for it.
fn corpus_input(job: &Path) -> VerifyInput {
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(job.join("job.json")).unwrap()).unwrap();
    let setups = j["setups"].as_array().unwrap();
    assert_eq!(setups.len(), 1, "{}: one setup", job.display());
    let s = &setups[0];
    let shape = &s["stock"]["shape"]["box"];
    let (min, max) = (vec3(&shape["min"]), vec3(&shape["max"]));
    let o = &s["wcs"]["origin"];
    let pick = |w: &serde_json::Value, lo: f64, hi: f64| match w.as_str().unwrap() {
        "min" | "bottom" => lo,
        "max" | "top" => hi,
        "center" => (lo + hi) / 2.0,
        other => panic!("{}: stock corner {other}", job.display()),
    };
    let origin = if o.as_str() == Some("stock_top_center") {
        v((min.x + max.x) / 2.0, (min.y + max.y) / 2.0, max.z)
    } else if let Some(c) = o.get("stock_corner") {
        v(
            pick(&c["x"], min.x, max.x),
            pick(&c["y"], min.y, max.y),
            pick(&c["z"], min.z, max.z),
        )
    } else if let Some(e) = o.get("explicit") {
        vec3(e)
    } else {
        panic!("{}: WCS origin {o}", job.display())
    };
    let (smin, smax) = (min - origin, max - origin);
    let mut inp = input(box_mesh(smin, smax), smin, smax);
    inp.start = v(smin.x, smin.y, smax.z + 50.0);
    inp.tools.clear();
    for t in j["tools"].as_array().unwrap() {
        let t = &t["tool"];
        assert_eq!(t["cutter"]["kind"], "flat", "{}", job.display());
        let n = t["number"].as_u64().unwrap() as u32;
        let mut tool = flat_tool(n, num(&t["cutter"]["d"]));
        tool.flute_length = num(&t["flute_length"]);
        tool.shank_d = num(&t["shank_d"]);
        inp.tools.insert(n, tool);
    }
    let machine = j["machine"]["ref"]["id"].as_str().unwrap();
    let m: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo().join("machines").join(format!("{machine}.json"))).unwrap(),
    )
    .unwrap();
    inp.dialect = match m["controller"]["dialect"].as_str().unwrap() {
        "grbl" | "grbl-1.1" => Profile::grbl_1_1(),
        "linuxcnc" => Profile::rs274ngc(),
        d => panic!("{}: dialect {d}", job.display()),
    };
    inp
}

/// The program files of a corpus job: `expected.nc`, or `expected.T<n>.nc` for each tool.
fn corpus_files(golden: &Path) -> Vec<ProgramFile> {
    let mut names: Vec<String> = std::fs::read_dir(golden)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("expected") && n.ends_with(".nc"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let tool = n
                .strip_prefix("expected.T")
                .and_then(|t| t.strip_suffix(".nc"))
                .map(|t| t.parse().unwrap());
            ProgramFile {
                text: std::fs::read(golden.join(&n)).unwrap(),
                name: n,
                tool,
            }
        })
        .collect()
}

/// About `n` points spread over each file, its first and last lines, and past its end.
fn spread(files: &[ProgramFile], n: usize) -> Vec<SnapshotAt> {
    let mut at = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let lines = lines_of(f);
        let mut ls: Vec<usize> = (0..=n).map(|k| k * lines / n).collect();
        ls.extend([1, 2, lines.saturating_sub(1), lines + 1]);
        ls.sort();
        ls.dedup();
        at.extend(ls.into_iter().map(|line| SnapshotAt { file: fi, line }));
    }
    at
}

#[test]
fn playback_matches_snapshots_on_every_corpus_program() {
    let mut jobs: Vec<PathBuf> = std::fs::read_dir(repo().join("tests/golden"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    jobs.sort();
    let mut done = 0;
    for g in jobs {
        let name = g.file_name().unwrap().to_string_lossy().into_owned();
        let job = repo().join("corpus").join(&name);
        if !job.join("job.json").exists() {
            continue;
        }
        let files = corpus_files(&g);
        assert!(!files.is_empty(), "{name}: no program");
        // 0.1 mm cells keep the test to seconds; how the player follows `stock_snapshots`
        // does not depend on the cell size (the hand-written programs above use the owner's).
        let mut inp = corpus_input(&job);
        inp.resolution.cell = 0.1;
        let at = spread(&files, 12);
        agrees(&name, &files, &inp, &at);
        done += 1;
    }
    assert!(done >= 20, "{done} corpus jobs");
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
    let inp = corpus_input(&repo().join("corpus").join(name));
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
