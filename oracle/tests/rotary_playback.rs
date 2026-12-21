//! Snapshots and playback of a rotary setup's tri-dexel stock (M6.10; oracle.md §2 step 3,
//! "Snapshots" and "Playback"): `tri_dexel_snapshots` and `StockPlayer::tri_dexel` give, at
//! every line, bit for bit the tri-dexel stock of a run of the sequence cut off after that
//! line, all three ray directions. Each point is compared with a pass of its own, with one pass
//! for all points, with the player line by line, from a keyframe and point to point, and the
//! last with the stock the checking run judged. The machine, stock and part are those of
//! `rotary_judging.rs`: a fourth axis A about X, a 40 × 20 × 20 bar about it.

mod common;
use common::f;
use common::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::SnapshotAt;
use pathcraft_oracle::StockPlayer;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::region_snapshots;
use pathcraft_oracle::stock_snapshots;
use pathcraft_oracle::tri_dexel_snapshots;
use pathcraft_oracle::tridexel::TriDexel;
use pathcraft_oracle::verify_sequence_with_tri_dexel;

fn fourth_axis() -> Chain {
    let lin = |name: &str, d: Vec3| Joint {
        name: name.into(),
        dir: UnitVec3::new(d).expect("a unit vector"),
        kind: JointKind::Linear { limits: None },
        max_feed: 5000.0,
        max_accel: 500.0,
    };
    let a = Joint {
        name: "A".into(),
        dir: UnitVec3::X,
        kind: JointKind::Rotary {
            pivot: v(0.0, 0.0, 0.0),
            range: Range::Continuous,
        },
        max_feed: 3600.0,
        max_accel: 500.0,
    };
    Chain::new(
        vec![
            lin("X", v(1.0, 0.0, 0.0)),
            lin("Y", v(0.0, 1.0, 0.0)),
            lin("Z", v(0.0, 0.0, 1.0)),
            a,
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .expect("a valid chain")
}

/// The bar on the fourth axis at a 0.5 mm cell (coarse, so a pass per point stays short).
fn bar() -> VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, 8.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.kinematics = fourth_axis();
    inp.limits.axes.push(AxisLimit {
        name: 'A',
        min: None,
        max: None,
        max_feed: 3600.0,
    });
    inp.expect.clearance = Clearance::Cylinder {
        point: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 20.0,
        unit_body_in_fixtures: true,
    };
    inp.resolution.cell = 0.5;
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

/// One face at the current index: a zigzag at the machine's `z` across the bar.
fn face(z: f64) -> Vec<String> {
    let mut b = vec!["G0 X-5 Y-13".to_owned(), format!("G1 Z{} F300", f(z))];
    let mut y = -13.0;
    let mut right = true;
    while y <= 13.0 + 1e-9 {
        b.push(format!(
            "G1 X{} Y{} F1000",
            if right { 45 } else { -5 },
            f(y)
        ));
        right = !right;
        y += 6.0;
        if y <= 13.0 + 1e-9 {
            b.push(format!("G1 Y{}", f(y)));
        }
    }
    b.push("G0 Z30".to_owned());
    b
}

fn rotary_program(body: &[String]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary playback test)",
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
    l.extend(body.iter().cloned());
    l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
    l
}

/// The faces at `indices` (degrees), each cut at the machine's `z`.
fn faces(indices: &[(f64, f64)]) -> Vec<String> {
    let mut b = Vec::new();
    for &(a, z) in indices {
        b.push(format!("G0 A{}", f(a)));
        b.extend(face(z));
    }
    b
}

fn file(name: &str, lines: &[String]) -> ProgramFile {
    ProgramFile {
        name: name.into(),
        text: text(lines),
        tool: Some(1),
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

/// Every ray's intervals in all three directions, bit for bit.
fn bits(t: Option<&TriDexel>) -> Option<Vec<u32>> {
    let t = t?;
    let (nx, ny, nz) = (t.grid.nx, t.grid.ny, t.zl.nz);
    let mut out = Vec::new();
    let mut push = |v: Vec<[f32; 2]>| {
        out.push(u32::MAX); // a separator, so rays cannot run together
        for [a, b] in v {
            out.push(a.to_bits());
            out.push(b.to_bits());
        }
    };
    for j in 0..ny {
        for i in 0..nx {
            push(t.z_ray(i, j));
        }
    }
    for k in 0..nz {
        for j in 0..ny {
            push(t.x_ray(j, k));
        }
        for i in 0..nx {
            push(t.y_ray(i, k));
        }
    }
    Some(out)
}

/// Checks the snapshots and the player at every point against a pass of the point's own, and
/// the last point against the checking run's stock. Returns the points' stocks.
fn agrees(what: &str, files: &[ProgramFile], inp: &VerifyInput) -> Vec<Option<Vec<u32>>> {
    let at = every_line(files);
    let never = Cancel::never();
    let alone: Vec<_> = at
        .iter()
        .map(|&a| {
            let r = tri_dexel_snapshots(files, inp, &[a], &never).unwrap();
            bits(r.first().and_then(|r| r.as_ref()))
        })
        .collect();
    let one: Vec<_> = tri_dexel_snapshots(files, inp, &at, &never)
        .unwrap()
        .iter()
        .map(|t| bits(t.as_ref()))
        .collect();
    assert!(one == alone, "{what}: one pass and a pass per point differ");
    let mut p = StockPlayer::new(files, inp);
    let mut key = None;
    for (k, &a) in at.iter().enumerate() {
        p.advance_to(a).unwrap();
        assert!(
            bits(p.tri_dexel()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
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
        assert!(
            bits(kp.tri_dexel()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
            "{what}: the keyframe differs at file {} line {}",
            a.file,
            a.line
        );
    }
    let mut q = StockPlayer::new(files, inp);
    for (k, &a) in at.iter().enumerate().step_by(7) {
        q.advance_to(a).unwrap();
        assert!(
            bits(q.tri_dexel()).as_ref() == alone.get(k).and_then(|x| x.as_ref()),
            "{what}: point to point differs at file {} line {}",
            a.file,
            a.line
        );
    }
    // The checking run judged the same stock: the one stepping path (`RotaryRun::cut`).
    let (_, judged) = verify_sequence_with_tri_dexel(files, inp, &never).unwrap();
    assert!(
        bits(judged.as_ref()) == alone.last().cloned().flatten(),
        "{what}: the checking run's stock differs from the last snapshot"
    );
    alone
}

#[test]
fn a_bar_indexed_at_three_angles_plays_back_at_every_line() {
    let inp = bar();
    let files = [file(
        "faces",
        &rotary_program(&faces(&[(0.0, 8.0), (90.0, 8.0), (180.0, 8.0)])),
    )];
    let got = agrees("three indices", &files, &inp);
    let first = got
        .first()
        .cloned()
        .flatten()
        .expect("a stock before any move");
    let last = got.last().cloned().flatten().expect("a stock at the end");
    assert!(first != last, "the faces cut the stock");
    // On a rotary setup the heightmap and the thread region are not the judged stock.
    let end = SnapshotAt {
        file: 0,
        line: usize::MAX,
    };
    assert!(stock_snapshots(&files, &inp, &[end]).unwrap()[0].is_none());
    assert!(region_snapshots(&files, &inp, &[end], &Cancel::never()).unwrap()[0].is_none());
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(end).unwrap();
    assert!(p.stock().is_none() && p.take_changed().is_none());
}

#[test]
fn cylinder_stock_and_a_file_that_stops_reading_play_back_at_every_line() {
    let mut inp = bar();
    inp.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    let mut bad = faces(&[(270.0, 8.5)]);
    // After the pass through the middle at Y−1, which cuts.
    bad.insert(8, "G1 X Y".to_owned());
    let files = [
        file("face 90", &rotary_program(&faces(&[(90.0, 8.0)]))),
        file("face 270, unreadable", &rotary_program(&bad)),
    ];
    let got = agrees("cylinder stock", &files, &inp);
    let at = every_line(&files);
    let after_first = at
        .iter()
        .position(|a| a.file == 0 && a.line == usize::MAX)
        .and_then(|k| got.get(k).cloned().flatten())
        .expect("the stock after the first file");
    // The second file stops reading, so its end shows the stock from before it, though its
    // first lines cut.
    assert_eq!(got.last().cloned().flatten(), Some(after_first.clone()));
    assert!(
        at.iter()
            .zip(&got)
            .filter(|(a, _)| a.file == 1)
            .any(|(_, s)| s.as_ref() != Some(&after_first)),
        "the second file's first lines cut before it stops reading"
    );
}

/// Steps a player through every line and checks that each ray changed since the last point
/// passes through `take_changed_tri_dexel`'s box. Returns how many points had a box.
fn box_holds_changes(what: &str, files: &[ProgramFile], inp: &VerifyInput) -> usize {
    let mut p = StockPlayer::new(files, inp);
    let mut prev = p.tri_dexel().cloned().expect("a tri-dexel stock");
    let mut boxes = 0;
    for a in every_line(files) {
        p.advance_to(a).unwrap();
        let now = p.tri_dexel().cloned().expect("a tri-dexel stock");
        let changed = p.take_changed_tri_dexel();
        let inside = |lo: f64, hi: f64, x: f64| x >= lo && x <= hi;
        let (nx, ny, nz) = (now.grid.nx, now.grid.ny, now.zl.nz);
        let fail = |ray: &str| -> ! {
            panic!(
                "{what}: file {} line {}: {ray} changed outside {changed:?}",
                a.file, a.line
            )
        };
        for j in 0..ny {
            for i in 0..nx {
                if now.z_ray(i, j) != prev.z_ray(i, j) {
                    let Some((lo, hi)) = changed else {
                        fail("a Z ray")
                    };
                    let (x, y) = (now.grid.cx(i), now.grid.cy(j));
                    if !(inside(lo.x, hi.x, x) && inside(lo.y, hi.y, y)) {
                        fail("a Z ray");
                    }
                }
            }
        }
        for k in 0..nz {
            let z = now.cz(k);
            for j in 0..ny {
                if now.x_ray(j, k) != prev.x_ray(j, k) {
                    let Some((lo, hi)) = changed else {
                        fail("an X ray")
                    };
                    if !(inside(lo.y, hi.y, now.grid.cy(j)) && inside(lo.z, hi.z, z)) {
                        fail("an X ray");
                    }
                }
            }
            for i in 0..nx {
                if now.y_ray(i, k) != prev.y_ray(i, k) {
                    let Some((lo, hi)) = changed else {
                        fail("a Y ray")
                    };
                    if !(inside(lo.x, hi.x, now.grid.cx(i)) && inside(lo.z, hi.z, z)) {
                        fail("a Y ray");
                    }
                }
            }
        }
        boxes += usize::from(changed.is_some());
        prev = now;
    }
    boxes
}

#[test]
fn the_changed_box_holds_every_changed_ray() {
    let inp = bar();
    let files = [file(
        "faces",
        &rotary_program(&faces(&[(0.0, 8.0), (90.0, 8.0)])),
    )];
    assert!(
        box_holds_changes("faces", &files, &inp) > 0,
        "the faces changed some rays"
    );
}

/// A slot through the bar's middle at the index `a`: deeper than the flutes, so the cutter's
/// column above them cuts too (oracle.md §2 step 3, "upward without end").
fn slot(a: f64) -> Vec<String> {
    rotary_program(&[
        format!("G0 A{}", f(a)),
        "G0 X-5 Y0".to_owned(),
        "G1 Z0 F300".to_owned(),
        "G1 X45 F1000".to_owned(),
        "G0 Z30".to_owned(),
    ])
}

/// Review of #609, B1: the box stopped at the flutes' top, while the cut reaches upward
/// without end, so rays above the flutes changed outside it.
#[test]
fn the_changed_box_holds_a_cut_deeper_than_the_flutes() {
    let mut short = bar();
    if let Some(t) = short.tools.get_mut(&1) {
        t.flute_length = 2.0;
    }
    for a in [0.0, 90.0] {
        let files = [file("slot", &slot(a))];
        let what = format!("short flutes at A{a}");
        assert!(
            box_holds_changes(&what, &files, &short) > 0,
            "{what}: it cuts"
        );
    }
    // A necked tool after a narrow one (the reviewer's first case). The oracle refuses a necked
    // end mill until it is modelled (#41), so the playback changes nothing; its box returns as
    // a check with that model.
    let mut necked = bar();
    necked.tools.insert(2, flat_tool(2, 2.0));
    if let Some(t) = necked.tools.get_mut(&1) {
        t.flute_length = 2.0;
        t.shank_d = 2.0;
    }
    let files = [
        ProgramFile {
            tool: Some(2),
            ..file("narrow slot", &slot(0.0))
        },
        file("necked slot", &slot(0.0)),
    ];
    assert_eq!(
        box_holds_changes("necked", &files, &necked),
        0,
        "necked: refused (#41)"
    );
}

/// Review of #609, B2: a feed that first commands A, at the angle assumed at the start, turns
/// the joint from anywhere (D66), so the checking run refuses it before its cut. A snapshot
/// run must refuse it too, or its last snapshot shows a cut the oracle never judged.
#[test]
fn a_feed_that_first_sets_the_angle_is_refused_in_every_run() {
    let inp = bar();
    let lines: Vec<String> = [
        "(PathCraft rotary playback test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "M3 S18000",
        "G0 X20 Y0",
        "G1 X20 Y0 Z5 A0 F300",
        "G0 Z30",
        "M5",
        "M9",
        "M30",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let files = [file("first A in a feed", &lines)];
    let got = agrees("first A in a feed", &files, &inp);
    assert_eq!(
        got.first().cloned().flatten(),
        got.last().cloned().flatten(),
        "the refused feed cuts in no run"
    );
    let (r, _) = verify_sequence_with_tri_dexel(&files, &inp, &Cancel::never()).unwrap();
    assert!(r.with_code(code::UNSUPPORTED_AXIS_MODE).count() > 0);
}

/// Review of #609, B3: every snapshot holds at least the stock's rays, so a call whose points
/// cannot fit is refused before the pass.
#[test]
fn too_many_tri_dexel_snapshots_are_refused_before_the_pass() {
    let inp = bar();
    let files = [file("faces", &rotary_program(&faces(&[(0.0, 8.0)])))];
    let rays = tri_dexel_snapshots(
        &files,
        &inp,
        &[SnapshotAt { file: 0, line: 0 }],
        &Cancel::never(),
    )
    .unwrap()
    .first()
    .cloned()
    .flatten()
    .expect("a tri-dexel stock")
    .rays() as u64;
    let n = pathcraft_oracle::MAX_SNAPSHOT_CELLS / rays + 1;
    let at = vec![SnapshotAt { file: 0, line: 0 }; usize::try_from(n).unwrap()];
    let e = tri_dexel_snapshots(&files, &inp, &at, &Cancel::never()).unwrap_err();
    assert_eq!(e.code, code::INVALID_INPUT, "{}", e.message);
    // The refusal before the pass names the rays per snapshot; one during it would not.
    assert!(e.message.contains("rays each"), "{}", e.message);
}

#[test]
fn a_cancelled_snapshot_is_an_error() {
    let inp = bar();
    let files = [file("faces", &rotary_program(&faces(&[(0.0, 8.0)])))];
    let set = Cancel::new();
    set.set();
    let end = SnapshotAt {
        file: 0,
        line: usize::MAX,
    };
    let e = tri_dexel_snapshots(&files, &inp, &[end], &set).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
}

#[test]
fn a_table_setup_has_no_tri_dexel_snapshot() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -5.0), v(20.0, 20.0, 0.0)),
        v(0.0, 0.0, -5.0),
        v(20.0, 20.0, 0.0),
    );
    inp.resolution.cell = 0.5;
    let files = [file(
        "facing",
        &common::program(&facing(0.0, 20.0, 0.0, 20.0, -1.0, 4.0)),
    )];
    let at = every_line(&files);
    let t = tri_dexel_snapshots(&files, &inp, &at, &Cancel::never()).unwrap();
    assert!(t.iter().all(Option::is_none));
    let mut p = StockPlayer::new(&files, &inp);
    p.advance_to(SnapshotAt {
        file: 0,
        line: usize::MAX,
    })
    .unwrap();
    assert!(p.tri_dexel().is_none() && p.take_changed_tri_dexel().is_none());
    assert!(
        p.stock().is_some(),
        "the heightmap is the judged stock there"
    );
}

/// Review of #609's fixes, S1: a cut that fails on too many intervals has already changed
/// rays, and the file goes on, so the changed box must hold them. A 0.02 mm cutter combs the
/// bar with 255 Y slots, splitting the X rays at Z 0; the 256th, at a cell centre, lowers its
/// Z rays and then fails.
#[test]
fn a_cut_that_fails_partway_still_marks_its_rays_changed() {
    let mut inp = bar();
    if let Some(t) = inp.tools.get_mut(&1) {
        *t = flat_tool(1, 0.02);
    }
    let mut body = vec!["G0 A0".to_owned()];
    let slot = |x: f64| {
        [
            format!("G0 X{} Y-13", f(x)),
            "G1 Z0 F300".to_owned(),
            "G1 Y13 F1000".to_owned(),
            "G0 Z30".to_owned(),
        ]
    };
    for n in 0..255 {
        body.extend(slot(1.0 + 0.07 * f64::from(n)));
    }
    body.extend(slot(20.25));
    let files = [file("comb", &rotary_program(&body))];
    assert!(box_holds_changes("comb", &files, &inp) > 0, "the comb cuts");
}

/// Issue #44: on a rotary setup `StockPlayer::memory_bytes` counts the tri-dexel, 8 bytes per
/// ray entry and interval (the unit `MAX_SNAPSHOT_CELLS` counts), and grows as the faces split
/// rays.
#[test]
fn memory_bytes_counts_the_tri_dexel() {
    let inp = bar();
    let files = [file(
        "faces",
        &rotary_program(&faces(&[(0.0, 8.0), (90.0, 8.0), (180.0, 8.0)])),
    )];
    let mut p = StockPlayer::new(&files, &inp);
    let t0 = p.tri_dexel().expect("a tri-dexel").intervals() as usize * 8;
    assert!(p.memory_bytes() >= t0 && t0 > 0);
    p.advance_to(SnapshotAt {
        file: 0,
        line: usize::MAX,
    })
    .unwrap();
    let t1 = p.tri_dexel().expect("a tri-dexel").intervals() as usize * 8;
    assert!(p.memory_bytes() >= t1, "{} {t1}", p.memory_bytes());
    assert_eq!(p.tri_dexel().map(|t| t.memory_bytes()), Some(t1));
}
