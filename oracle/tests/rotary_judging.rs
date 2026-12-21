//! Rotary setups judged on the tri-dexel stock (M6.8, D68; oracle.md §2 step 3): the cut at
//! every index, the exact part check and the workpiece-frame fixtures in the frame where the tool
//! axis is +Z, machine-frame fixtures in machine coordinates, and rapids at a turned axis
//! against the stock. Hand-written programs with injected faults, each found at its line.
//!
//! The machine is a fourth axis (A about X through the WCS origin, D63), the clearance
//! cylinder `safe_r` = 20 mm, T1 the 6 mm flat cutter. The stock is a 40 × 20 × 20 mm bar about
//! the axis and the part a 40 × 16 × 16 mm bar inside it: each face is 2 mm under the stock's.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_kin::Chain;
use pathcraft_kin::Joint;
use pathcraft_kin::JointKind;
use pathcraft_kin::Range;
use pathcraft_oracle::AxisLimit;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::Report;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

fn fourth_axis() -> Chain {
    let lin = |name: &str, d: pathcraft_geom::Vec3| Joint {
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

fn bar() -> pathcraft_oracle::VerifyInput {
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
    inp.resolution.cell = 0.25;
    inp.start = v(0.0, 0.0, 30.0);
    inp
}

/// The report passes (kept as a helper: the tests read it as they did while the leftover and
/// coverage judging on the rays was still refused).
fn passes(r: &Report) -> bool {
    r.pass
}

/// One face at the current index: a zigzag at the machine's `z` across the bar, from beside
/// it, back up to Z30.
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
        y += 4.0;
        if y <= 13.0 + 1e-9 {
            b.push(format!("G1 Y{}", f(y)));
        }
    }
    b.push("G0 Z30".to_owned());
    b
}

fn program(body: &[String]) -> Vec<String> {
    let mut l: Vec<String> = [
        "(PathCraft rotary judging test)",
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

/// A square bar faced at 0, 90, 180 and 270 degrees down to the part on each face: no gouge,
/// no contact, and the removed volume is the stock less the part, 16 000 − 10 240 mm³, within
/// the rays' sampling of the four faces.
#[test]
fn a_square_bar_faced_at_four_indices() {
    let l = program(&faces(&[
        (0.0, 8.0),
        (90.0, 8.0),
        (180.0, 8.0),
        (270.0, 8.0),
    ]));
    let r = verify(&text(&l), &bar());
    assert!(passes(&r), "{:?}", blocks(&r));
    let removed = r.metrics.removed_volume_mm3;
    let want = 16000.0 - 10240.0;
    assert!(
        (removed - want).abs() < 4.0 * 40.0 * 20.0 * 0.25,
        "{removed} vs {want}"
    );
    assert!(r.metrics.grid_cells > 0 && r.metrics.cell_mm == 0.25);
}

/// An injected gouge at A = 90: the face cut 0.5 mm into the part is `gouge` (the exact check,
/// turned), first at the pass that reaches the part (the one at y = −13 stays beside it).
#[test]
fn a_gouge_at_a_turned_index_is_found_at_its_line() {
    let l = program(&faces(&[(90.0, 7.5)]));
    let r = verify(&text(&l), &bar());
    assert!(!r.pass);
    // The rays find it too, in the final stock (no move to blame: line 0).
    let rays: Vec<_> = r
        .with_code(code::GOUGE)
        .filter(|f| {
            f.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("tri-dexel"))
        })
        .collect();
    assert_eq!(rays.len(), 1, "{:?}", blocks(&r));
    assert!(
        (rays[0].value.expect("a depth") - 0.5).abs() < 0.01,
        "{:?}",
        rays[0]
    );
    let g: Vec<_> = r
        .with_code(code::GOUGE)
        .filter(|f| {
            !f.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("tri-dexel"))
        })
        .collect();
    assert!(!g.is_empty(), "{:?}", blocks(&r));
    let first = g.iter().map(|f| f.line).min().expect("a line");
    assert_eq!(
        first,
        line_of(&l, "G1 X-5 Y-9.000 F1000"),
        "{:?}",
        blocks(&r)
    );
    let depth = g.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((depth - 0.5).abs() < 1e-3, "{depth}");
    assert!(
        g.iter()
            .all(|f| f.detail.as_deref() == Some("exact, turned"))
    );
}

/// The turned frame is cached by axis, so it holds the part however it was first built: with a
/// workpiece-frame clamp present, whose check builds the frame first, the injected gouge at
/// A = 90 is still found by the exact check (before, the frame was built without the part and
/// the exact check found nothing).
#[test]
fn a_gouge_beside_a_turned_clamp_is_found() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "far clamp".into(),
        min: v(50.0, -12.0, -12.0),
        max: v(53.0, 12.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let l = program(&faces(&[(90.0, 7.5)]));
    let r = verify(&text(&l), &inp);
    let g: Vec<_> = r
        .with_code(code::GOUGE)
        .filter(|f| f.detail.as_deref() == Some("exact, turned"))
        .collect();
    assert!(!g.is_empty(), "{:?}", blocks(&r));
    let depth = g.iter().filter_map(|f| f.value).fold(0.0f64, f64::max);
    assert!((depth - 0.5).abs() < 1e-3, "{depth}");
}

/// A workpiece-frame clamp at the bar's end turns with the part: facing at A = 90 runs into
/// it, `fixture_contact`; at a depth that stays above it, nothing.
#[test]
fn a_workpiece_frame_clamp_turns_with_the_part() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "end clamp".into(),
        min: v(41.0, -12.0, -12.0),
        max: v(44.0, 12.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let l = program(&faces(&[(90.0, 8.0)]));
    let r = verify(&text(&l), &inp);
    assert!(r.count(code::FIXTURE_CONTACT) >= 1, "{:?}", blocks(&r));
    let mut clear = bar();
    clear.fixtures.push(KeepOut {
        name: "far clamp".into(),
        min: v(50.0, -12.0, -12.0),
        max: v(53.0, 12.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let r = verify(&text(&l), &clear);
    assert!(passes(&r), "{:?}", blocks(&r));
}

/// A machine-frame keep-out (a rotary unit's body, say) does not turn: an index rotation with
/// the tool standing in it is `fixture_contact` at that line, judged in machine coordinates (the
/// move that brought the tool there is found too).
#[test]
fn a_machine_frame_keep_out_is_judged_during_a_rotation() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "unit body".into(),
        min: v(18.0, -2.0, 24.0),
        max: v(22.0, 2.0, 32.0),
        frame: FixtureFrame::Machine,
    });
    let l = program(&["G0 X20 Y0".to_owned(), "G0 A90".to_owned()]);
    let r = verify(&text(&l), &inp);
    let f: Vec<_> = r.with_code(code::FIXTURE_CONTACT).collect();
    assert!(
        f.iter().any(|x| x.line == line_of(&l, "G0 A90")),
        "{:?}",
        blocks(&r)
    );
    // Beside the body, the same rotation is clear.
    let l = program(&["G0 X30 Y0".to_owned(), "G0 A90".to_owned()]);
    let r = verify(&text(&l), &inp);
    assert!(
        r.with_code(code::FIXTURE_CONTACT)
            .all(|x| x.line != line_of(&l, "G0 A90")),
        "{:?}",
        blocks(&r)
    );
}

/// A descent along the tool axis at A = 90 stops the standoff (1 mm) short of the stock: 0.5 mm
/// above it is `rapid_clearance`, 2 mm is fine.
#[test]
fn a_descent_at_a_turned_axis_keeps_the_standoff() {
    let short = program(&[
        "G0 A90".to_owned(),
        "G0 X20 Y0".to_owned(),
        "G0 Z10.5".to_owned(),
    ]);
    let r = verify(&text(&short), &bar());
    let f: Vec<_> = r.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&short, "G0 Z10.5"));
    assert!(
        (f[0].value.expect("a value") - 0.5).abs() < 0.01,
        "{:?}",
        f[0]
    );
    let ok = program(&[
        "G0 A90".to_owned(),
        "G0 X20 Y0".to_owned(),
        "G0 Z12".to_owned(),
    ]);
    assert!(passes(&verify(&text(&ok), &bar())));
}

/// Round stock: a face cut at A = 90 on a cylinder of radius 10 about the axis removes the
/// circular segment above the cut along the bar, without a block.
#[test]
fn cylinder_stock_is_cut_at_a_turned_index() {
    let mut inp = bar();
    inp.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    let l = program(&faces(&[(90.0, 8.0)]));
    let r = verify(&text(&l), &inp);
    assert!(passes(&r), "{:?}", blocks(&r));
    // The segment of a circle of radius 10 above a chord 8 from its centre, times 40 mm.
    let (rad, d) = (10.0f64, 8.0f64);
    let seg = rad * rad * pathcraft_geom::m::acos(d / rad) - d * (rad * rad - d * d).sqrt();
    let want = seg * 40.0;
    let removed = r.metrics.removed_volume_mm3;
    assert!((removed - want).abs() < 0.15 * want, "{removed} vs {want}");
}

/// The part's six faces (`box_mesh`: 0–1 bottom, 2–3 top, 4–5 y = −8, 6–7 y = +8, 8–9 x = 0,
/// 10–11 x = 40), each its own face.
fn six_faces() -> Option<Vec<u32>> {
    Some((0..12u32).map(|t| t / 2).collect())
}

/// Coverage per face (M6.8): the four long faces of the square bar faced at 0, 90, 180 and 270
/// degrees are covered; leave out the face at 270 and that face alone is reported, with its
/// leftover, and its coverage drops.
#[test]
fn coverage_is_reported_per_face() {
    let mut inp = bar();
    inp.expect.faces = six_faces();
    let all = program(&faces(&[
        (0.0, 8.0),
        (90.0, 8.0),
        (180.0, 8.0),
        (270.0, 8.0),
    ]));
    let r = verify(&text(&all), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    assert!(r.metrics.tri_dexel);
    assert!(r.blind_spot.starts_with("Tri-dexel"));
    let long: Vec<_> = r
        .metrics
        .coverage_by_face
        .iter()
        .filter(|f| f.face < 4)
        .collect();
    assert_eq!(long.len(), 4, "{:?}", r.metrics.coverage_by_face);
    for f in &long {
        assert!(f.coverage_pct.is_some_and(|c| c >= 99.5), "{f:?}");
    }
    // Every face is listed (review of #604): the bar's end faces lie on the stock's, so no ray
    // samples them; they are there with no samples and no coverage, never read as covered.
    let ids: std::collections::BTreeSet<u32> = six_faces().expect("faces").into_iter().collect();
    let listed: std::collections::BTreeSet<u32> =
        r.metrics.coverage_by_face.iter().map(|f| f.face).collect();
    assert_eq!(listed, ids, "{:?}", r.metrics.coverage_by_face);
    for f in &r.metrics.coverage_by_face {
        assert_eq!(f.samples == 0, f.coverage_pct.is_none(), "{f:?}");
    }
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    let three = program(&faces(&[(0.0, 8.0), (90.0, 8.0), (180.0, 8.0)]));
    let r = verify(&text(&three), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let left: Vec<_> = r.with_code(code::UNEXPECTED_LEFTOVER).collect();
    assert_eq!(left.len(), 1, "{:?}", r.findings);
    let low: Vec<_> = r
        .metrics
        .coverage_by_face
        .iter()
        .filter(|f| f.coverage_pct.is_some_and(|c| c < 99.5))
        .collect();
    assert_eq!(low.len(), 1, "{:?}", r.metrics.coverage_by_face);
    assert!(
        left[0].message.contains(&format!("face {}", low[0].face)),
        "{}",
        left[0].message
    );
    assert!(
        (left[0].value.expect("an excess") - 2.0).abs() < 0.05,
        "{:?}",
        left[0]
    );
}

/// A faces list that does not fit the part is `invalid_input`.
#[test]
fn faces_that_do_not_fit_the_part_are_invalid_input() {
    let mut inp = bar();
    inp.expect.faces = Some(vec![0; 11]);
    let r = verify(&text(&program(&[])), &inp);
    assert_eq!(r.count(code::INVALID_INPUT), 1, "{:?}", blocks(&r));
}

/// Target faces (M2h.13) are judged on the heightmap only: on a rotary setup the mask is
/// `unsupported`, never silently dropped, while the same program without it passes.
#[test]
fn target_faces_on_a_rotary_setup_are_unsupported() {
    let l = program(&faces(&[
        (0.0, 8.0),
        (90.0, 8.0),
        (180.0, 8.0),
        (270.0, 8.0),
    ]));
    let mut inp = bar();
    let n = inp.part.triangle_count();
    inp.expect.target_triangles = Some(vec![true; n]);
    let r = verify(&text(&l), &inp);
    assert_eq!(r.count(code::UNSUPPORTED), 1, "{:?}", blocks(&r));
    assert!(!r.pass);
    assert!(passes(&verify(&text(&l), &bar())));
}

/// Agreement with the heightmap where the two can be compared exactly (oracle.md §2 step 4,
/// "On the tri-dexel rays"): a bar whose only stock is a slab on top, faced at A = 0, judged as
/// a rotary setup on the rays and as a table setup on the heightmap. Both cover it fully, or
/// both miss it when the facing stops 0.05 mm high (past `scallop_max + tol.leftover`), with the
/// same worst leftover within one cell; the exact check's gouges and the rapid findings are the
/// same, line for line.
#[test]
fn the_rays_agree_with_the_heightmap_on_a_top_slab() {
    let part = box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, 8.0));
    let rotary = |z: f64| {
        let mut inp = bar();
        inp.part = part.clone();
        inp.stock = StockShape::Box {
            min: v(0.0, -8.0, -8.0),
            max: v(40.0, 8.0, 10.0),
        };
        let l = program(&faces(&[(0.0, z)]));
        verify(&text(&l), &inp)
    };
    let table = |z: f64| {
        let mut inp = input(part.clone(), v(0.0, -8.0, -8.0), v(40.0, 8.0, 10.0));
        inp.resolution.cell = 0.25;
        inp.start = v(0.0, 0.0, 30.0);
        inp.expect.clearance = Clearance::Plane { z: 20.0 };
        let mut l: Vec<String> = [
            "(PathCraft rotary judging test)",
            "G21",
            "G17 G90 G91.1 G94",
            "G40 G80 G49",
            "G54",
            "G0 Z30",
            "M3 S18000",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        l.extend(face(z));
        l.extend(["G0 Z30", "M5", "M9", "M30"].iter().map(|s| s.to_string()));
        verify(&text(&l), &inp)
    };
    for z in [8.0, 8.05, 7.8] {
        let (rot, tab) = (rotary(z), table(z));
        let key = |r: &Report, c: &str| -> Vec<(usize, String)> {
            r.with_code(c)
                .filter(|f| {
                    f.detail.as_deref() == Some("exact")
                        || f.detail.as_deref() == Some("exact, turned")
                        || c != code::GOUGE
                })
                .map(|f| (f.line, f.code.to_string()))
                .collect()
        };
        // The table program has neither the preamble's `G0 A0` nor the index's own `G0 A0.000`:
        // its lines are two before the rotary program's.
        let shift = |v: Vec<(usize, String)>| -> Vec<(usize, String)> {
            v.into_iter().map(|(l, c)| (l - 2, c)).collect()
        };
        for c in [code::GOUGE, code::RAPID_CONTACT, code::RAPID_CLEARANCE] {
            assert_eq!(shift(key(&rot, c)), key(&tab, c), "z = {z}, {c}");
        }
        if z >= 8.0 {
            assert!(
                (rot.metrics.coverage_pct - tab.metrics.coverage_pct).abs() < 0.5,
                "z = {z}: {} vs {}",
                rot.metrics.coverage_pct,
                tab.metrics.coverage_pct
            );
            assert!(
                (rot.metrics.max_leftover_mm - tab.metrics.max_leftover_mm).abs() <= 0.25,
                "z = {z}: {} vs {}",
                rot.metrics.max_leftover_mm,
                tab.metrics.max_leftover_mm
            );
        } else {
            assert!(rot.count(code::GOUGE) > 0 && tab.count(code::GOUGE) > 0);
            assert!(
                (rot.metrics.max_gouge_mm - tab.metrics.max_gouge_mm).abs() <= 0.25,
                "z = {z}: {} vs {}",
                rot.metrics.max_gouge_mm,
                tab.metrics.max_gouge_mm
            );
        }
    }
}

/// A hexagonal prism along X, its flats `d` from the axis, from x = 0 to `len`: faces 0–5 its
/// sides (the side between the corners at 60k° and 60(k+1)°), 6 and 7 its ends.
fn hex_bar(d: f64, len: f64) -> (pathcraft_mesh::Mesh, Vec<u32>) {
    let r = d * 2.0 / 3.0f64.sqrt();
    let h = 3.0f64.sqrt() / 2.0;
    let corner = [
        (1.0, 0.0),
        (0.5, h),
        (-0.5, h),
        (-1.0, 0.0),
        (-0.5, -h),
        (0.5, -h),
    ];
    let mut verts = Vec::new();
    for x in [0.0, len] {
        for (c, s) in corner {
            verts.push(v(x, r * c, r * s));
        }
    }
    let mut tris = Vec::new();
    let mut ids = Vec::new();
    for k in 0..6u32 {
        let k1 = (k + 1) % 6;
        tris.push([k, k1, 6 + k1]);
        tris.push([k, 6 + k1, 6 + k]);
        ids.extend([k, k]);
    }
    for k in 1..5u32 {
        tris.push([0, k + 1, k]);
        ids.push(6);
        tris.push([6, 6 + k, 6 + k + 1]);
        ids.push(7);
    }
    (
        pathcraft_mesh::Mesh::new(verts, tris).expect("a closed prism"),
        ids,
    )
}

/// The exit row's part in small (roadmap M6, M6.18): a hex bar from round stock, faced at six
/// 60° indices down to its flats, covered on every side face (≥ 99.5 %), without a block.
#[test]
fn a_hex_bar_from_round_stock_is_covered_on_every_face() {
    let (part, ids) = hex_bar(8.0, 40.0);
    let mut inp = bar();
    inp.part = part;
    inp.expect.faces = Some(ids);
    inp.stock = StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 10.0,
        length: 40.0,
    };
    let indices: Vec<(f64, f64)> = (0..6).map(|k| (60.0 * k as f64, 8.0)).collect();
    let l = program(&faces(&indices));
    let r = verify(&text(&l), &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let sides: Vec<_> = r
        .metrics
        .coverage_by_face
        .iter()
        .filter(|f| f.face < 6)
        .collect();
    assert_eq!(sides.len(), 6, "{:?}", r.metrics.coverage_by_face);
    for f in sides {
        assert!(
            f.coverage_pct.is_some_and(|c| c >= 99.5) && f.samples > 0,
            "{f:?}"
        );
    }
}

/// The turned exact check cannot judge a move (here the part cannot be turned to the tool
/// axis: a far vertex no triangle uses overflows in the turn at A = 45): that is its own
/// block finding, and the move still cuts the stock, as a run without checks cuts it. Before
/// the fix the failure ended the move, so the stock missed its cut.
#[test]
fn a_move_the_turned_exact_check_cannot_judge_still_cuts() {
    let mut inp = bar();
    let part = &inp.part;
    let mut verts = part.vertices().to_vec();
    verts.push(v(0.0, 1.7e308, 1.7e308));
    inp.part = pathcraft_mesh::Mesh::new(verts, part.triangles().to_vec()).expect("a mesh");
    let l = program(&faces(&[(45.0, 9.0)]));
    let r = verify(&text(&l), &inp);
    assert!(
        r.with_code(code::UNSUPPORTED)
            .any(|f| f.message.contains("cannot be turned")),
        "{:?}",
        blocks(&r)
    );
    assert!(!r.pass);
    // The corners of the bar at 45° stand 14.1 mm from the axis: the face at 9 mm cuts them.
    assert!(
        r.metrics.removed_volume_mm3 > 100.0,
        "the moves cut: {} mm³",
        r.metrics.removed_volume_mm3
    );
}

/// Just past the limits the rays and the turned checks hold at a turned index (review of
/// #601's follow-up; AGENTS.md: a relaxed check ships with a test just past its limit). M6.6
/// refused these as `unsupported_axis_mode`; M6.8 judges them, with the existing limits:
/// - a face at A = 90 cut 0.011 mm into the part (`tol.gouge` 0.01) is `gouge`, 0.009 mm is not;
/// - with all four faces cut, the one at A = 90 left 0.031 mm proud is `unexpected_leftover`,
///   0.029 mm is not: the limit is `scallop_max + tol.leftover` (0.01 + 0.02), as on the
///   heightmap path;
/// - a descent at A = 90 that stops 0.999 mm over the stock (`rapid_standoff_mm` 1.0) is
///   `rapid_clearance`, 1.001 mm is not.
#[test]
fn the_rotary_limits_hold_just_past_them() {
    let tol = tolerances();
    assert_eq!(
        (tol.gouge_mm, tol.leftover_mm, tol.rapid_standoff_mm),
        (0.01, 0.02, 1.0)
    );
    assert_eq!(bar().expect.scallop_max, 0.01);
    let gouge = |z: f64| {
        let r = verify(&text(&program(&faces(&[(90.0, z)]))), &bar());
        r.count(code::GOUGE)
    };
    assert!(gouge(8.0 - 0.011) >= 1, "0.011 mm into the part");
    assert_eq!(gouge(8.0 - 0.009), 0, "0.009 mm into the part");

    let leftover = |z: f64| {
        let r = verify(
            &text(&program(&faces(&[
                (0.0, 8.0),
                (90.0, z),
                (180.0, 8.0),
                (270.0, 8.0),
            ]))),
            &bar(),
        );
        r.count(code::UNEXPECTED_LEFTOVER)
    };
    assert!(leftover(8.0 + 0.031) >= 1, "0.031 mm proud");
    assert_eq!(leftover(8.0 + 0.029), 0, "0.029 mm proud");

    let descent = |z: &str| {
        let l = program(&[
            "G0 A90".to_owned(),
            "G0 X20 Y0".to_owned(),
            format!("G0 Z{z}"),
        ]);
        verify(&text(&l), &bar()).count(code::RAPID_CLEARANCE)
    };
    assert_eq!(descent("10.999"), 1, "0.999 mm over the stock");
    assert_eq!(descent("11.001"), 0, "1.001 mm over the stock");
}

/// A rapid through a workpiece-frame clamp inside the box it spans is never passed (review of
/// #604, B1). At A = 0 a coordinated rapid from (45, −20, 30) to (55, 20, 5), beside the bar's
/// end, spans a 10 × 40 mm footprint from z = 5 up; a clamp at x 49–51, y ±1, z 10–12 lies over
/// the footprint's middle, 4 mm from its sides (more than the 3 mm radius), clear of every column
/// over the box's edges, and moving Z first the shank sweeps through it. The clearance cylinder
/// takes the clamps' extent along its axis as the work's, so the rapid comes over the work
/// inside the cylinder and is `rapid_clearance` first; a rapid that reaches the fixture check is
/// more than the tool's radius from every clamp. The fixture check itself takes the tool's
/// column over the whole box, as the table's rapid sweep does (`fixture::column_over_polytope`,
/// its unit test). Above the clamp, outside the cylinder, the same rapid is clear.
#[test]
fn a_rapid_through_a_clamp_inside_its_box_is_blocked() {
    let mut inp = bar();
    inp.fixtures.push(KeepOut {
        name: "middle clamp".into(),
        min: v(49.0, -1.0, 10.0),
        max: v(51.0, 1.0, 12.0),
        frame: FixtureFrame::Workpiece,
    });
    let l = program(&[
        "G0 X45 Y-20".to_owned(),
        "G0 Z30".to_owned(),
        "G0 X55 Y20 Z5".to_owned(),
        "G0 Z30".to_owned(),
    ]);
    let r = verify(&text(&l), &inp);
    assert!(!r.pass);
    let f: Vec<_> = r.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&l, "G0 X55 Y20 Z5"));
    let above = program(&[
        "G0 X45 Y-20".to_owned(),
        "G0 Z30".to_owned(),
        "G0 X55 Y20 Z20".to_owned(),
        "G0 Z30".to_owned(),
    ]);
    let r = verify(&text(&above), &inp);
    assert!(passes(&r), "{:?}", blocks(&r));
}

/// The rays take the smaller allowance (review of #604, B3, until the owner decides): with
/// `allowance_xy` 0.3 (walls roughed) and `allowance_z` 0 (floors finished), a face left
/// 0.25 mm proud is `unexpected_leftover`. The larger allowance would have hidden it; the rays
/// measure in three dimensions and cannot tell a wall from a floor.
#[test]
fn the_rays_take_the_smaller_allowance() {
    let mut inp = bar();
    inp.expect.allowance_xy = 0.3;
    inp.expect.allowance_z = 0.0;
    let l = program(&faces(&[
        (0.0, 8.0),
        (90.0, 8.25),
        (180.0, 8.0),
        (270.0, 8.0),
    ]));
    let r = verify(&text(&l), &inp);
    assert!(r.count(code::UNEXPECTED_LEFTOVER) >= 1, "{:?}", r.findings);
}

/// Faces on a table setup are refused (review of #604): the table judges coverage on the
/// heightmap, not per face, so a faces list there would be checked and then ignored.
#[test]
fn faces_on_a_table_setup_are_unsupported() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -2.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.expect.faces = Some(vec![0; 12]);
    let r = verify(&text(&program(&[])), &inp);
    assert!(
        r.with_code(code::UNSUPPORTED)
            .any(|f| f.message.contains("`expect.faces`")),
        "{:?}",
        blocks(&r)
    );
    assert!(!r.pass);
}

/// A rapid descent past a workpiece clamp with the cutter wider than its shank (re-review of
/// #604): a 10 mm cutter on a 6 mm shank, 10 mm flutes, comes down at X45 beside a clamp at
/// x 49..51, z 14..17. Such a tool is a necked end mill, which the oracle refuses until it is
/// modelled (#41), so neither descent passes; the clamp contact at X45 and the clearance at
/// X43.99 return as checks with that model.
#[test]
fn a_descent_past_a_clamp_with_a_wide_cutter_is_blocked() {
    let mut inp = bar();
    let t = inp.tools.get_mut(&1).expect("tool 1");
    t.cutter = pathcraft_tool::Cutter::Flat { d: 10.0 };
    t.shank_d = 6.0;
    t.flute_length = 10.0;
    inp.fixtures.push(KeepOut {
        name: "high clamp".into(),
        min: v(49.0, -1.0, 14.0),
        max: v(51.0, 1.0, 17.0),
        frame: FixtureFrame::Workpiece,
    });
    let down = |x: &str| {
        program(&[
            format!("G0 X{x} Y0"),
            "G0 Z2".to_owned(),
            "G0 Z30".to_owned(),
        ])
    };
    for x in ["45", "43.99"] {
        let r = verify(&text(&down(x)), &inp);
        assert!(!r.pass, "X{x}: {:?}", blocks(&r));
        assert!(
            r.with_code(code::UNSUPPORTED)
                .any(|f| f.message.contains("necked") && f.message.contains("#41")),
            "X{x}: {:?}",
            blocks(&r)
        );
    }
}
