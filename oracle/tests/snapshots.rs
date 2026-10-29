//! Stock snapshots in one pass (`stock_snapshots`, simulation playback): every snapshot is
//! bit for bit the stock `verify_sequence_with_stock` returns for the sequence cut off after its
//! line, on facing, arcs and helices, a split two-tool job, programs with checks that fire, a
//! program that fails to read part-way and one with `%` markers.

mod common;
use common::*;
use pathcraft_oracle::MAX_SNAPSHOT_CELLS;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::heightmap::Heightmap;
use pathcraft_oracle::prefix_files;
use pathcraft_oracle::stock_snapshots;
use pathcraft_oracle::verify_sequence_with_stock;

/// Every cell's height bits and blame tag.
fn bytes(h: &Option<Heightmap>) -> Option<(pathcraft_oracle::heightmap::Grid, Vec<(u32, u32)>)> {
    let h = h.as_ref()?;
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

/// Snapshots at every line of every file (and past the end) agree with the cut-off sequence.
fn every_line_agrees(what: &str, files: &[ProgramFile], inp: &VerifyInput) -> usize {
    let mut at = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let n = f.text.iter().filter(|&&c| c == b'\n').count();
        at.extend((0..=n + 2).map(|line| SnapshotAt { file: fi, line }));
    }
    // In reverse, to check that the order of the points does not matter.
    at.reverse();
    let got = stock_snapshots(files, inp, &at).unwrap();
    assert_eq!(got.len(), at.len());
    for (a, g) in at.iter().zip(&got) {
        let (_, want) = verify_sequence_with_stock(&prefix_files(files, *a), inp);
        assert!(
            bytes(g) == bytes(&want),
            "{what}: snapshot after file {} line {} differs from the cut-off sequence",
            a.file,
            a.line
        );
    }
    at.len()
}

fn plate() -> VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    )
}

/// A helical entry and two rings (arcs in XY and a helix), as a pocket starts.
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
fn snapshots_match_the_cut_off_sequence_on_facing_arcs_and_a_split_job() {
    let inp = plate();
    let mut n = 0;
    n += every_line_agrees(
        "facing",
        &[file(
            "face",
            &program(&facing(-4.0, 44.0, 0.0, 40.0, -1.0, 4.0)),
            None,
        )],
        &inp,
    );
    n += every_line_agrees(
        "helix pocket",
        &[file("pocket", &helix_pocket(), None)],
        &inp,
    );

    // Two files, two tools, as a split job: T1 faces, T2 cuts a slot through the faced plate.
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
    n += every_line_agrees(
        "split job",
        &[
            file(
                "T1",
                &program(&facing(-4.0, 44.0, 0.0, 40.0, -1.0, 4.0)),
                Some(1),
            ),
            file("T2", &slot, Some(2)),
        ],
        &two,
    );
    assert!(n > 100, "{n} snapshots compared");
}

#[test]
fn snapshots_match_where_checks_fire_and_where_reading_fails() {
    let inp = plate();
    // A feed into the part (gouge) and a rapid through the stock (rapid_contact): the checks
    // fire in the full run and are skipped by the snapshot run; the stock must not differ.
    let bad = program(&[
        "G0 X20 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-7 F300".to_owned(),
        "G1 X30 F800".to_owned(),
        "G0 X10".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let (r, _) = verify_sequence_with_stock(&[file("bad", &bad, None)], &inp);
    assert!(r.count(pathcraft_oracle::code::GOUGE) > 0);
    assert!(r.count(pathcraft_oracle::code::RAPID_CONTACT) > 0);
    every_line_agrees("checks fire", &[file("bad", &bad, None)], &inp);

    // A word without a value part-way: the whole file does not read, its cut-off text does up to
    // the line before; the snapshots there come from the cut-off text.
    let mut broken = helix_pocket();
    broken.insert(9, "G1 X".to_owned());
    assert!(
        !verify_sequence_with_stock(&[file("b", &broken, None)], &inp)
            .0
            .pass
    );
    every_line_agrees("read error", &[file("b", &broken, None)], &inp);
    // ... and as the second file of a sequence, after one that reads.
    every_line_agrees(
        "read error, second file",
        &[file("a", &helix_pocket(), None), file("b", &broken, None)],
        &inp,
    );

    // `%` markers: a cut-off text has the opening one only.
    let mut marked = vec!["%".to_owned()];
    marked.extend(helix_pocket());
    marked.push("%".to_owned());
    every_line_agrees("% markers", &[file("m", &marked, None)], &inp);
}

#[test]
fn snapshots_are_the_same_bytes_on_one_and_eight_threads() {
    let inp = plate();
    let files = [file("pocket", &helix_pocket(), None)];
    let at: Vec<SnapshotAt> = (0..=18).map(|line| SnapshotAt { file: 0, line }).collect();
    let one: Vec<_> = stock_snapshots(&files, &inp, &at)
        .unwrap()
        .iter()
        .map(bytes)
        .collect();
    let eight: Vec<Vec<_>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    stock_snapshots(&files, &inp, &at)
                        .unwrap()
                        .iter()
                        .map(bytes)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for e in eight {
        assert!(e == one);
    }
}

#[test]
fn snapshot_requests_past_the_cell_cap_or_a_missing_file_are_errors() {
    let inp = plate();
    let files = [file("pocket", &helix_pocket(), None)];
    let cells = stock_snapshots(&files, &inp, &[SnapshotAt { file: 0, line: 3 }])
        .unwrap()
        .remove(0)
        .unwrap()
        .grid
        .cells() as u64;
    let fit = MAX_SNAPSHOT_CELLS / cells;
    let too_many: Vec<SnapshotAt> = (0..=fit)
        .map(|k| SnapshotAt {
            file: 0,
            line: k as usize % 10,
        })
        .collect();
    let e = stock_snapshots(&files, &inp, &too_many).unwrap_err();
    assert_eq!(e.code, pathcraft_oracle::code::INVALID_INPUT);
    assert!(e.message.contains("cells"), "{}", e.message);

    let e = stock_snapshots(&files, &inp, &[SnapshotAt { file: 1, line: 0 }]).unwrap_err();
    assert_eq!(e.code, pathcraft_oracle::code::INVALID_INPUT);
    assert!(stock_snapshots(&files, &inp, &[]).unwrap().is_empty());
}

#[test]
fn first_lines_keeps_whole_lines_with_their_terminators() {
    use pathcraft_oracle::first_lines;
    let t = b"G21\r\nG90\rG0 X1\nG1 X2";
    assert_eq!(first_lines(t, 0), b"");
    assert_eq!(first_lines(t, 1), b"G21\r\n");
    assert_eq!(first_lines(t, 2), b"G21\r\nG90\r");
    assert_eq!(first_lines(t, 3), b"G21\r\nG90\rG0 X1\n");
    assert_eq!(first_lines(t, 4), t);
    assert_eq!(first_lines(t, 99), t);
}
