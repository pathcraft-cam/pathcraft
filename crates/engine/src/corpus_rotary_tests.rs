//! M6's injected faults on the rotary corpus (M6.18; docs/roadmap.md, M6's exit criteria): the
//! hex bar's posted program (`corpus/49-hex-bar`) with a fault put in is a `block` finding at
//! the line of the fault. An index rotation with the tool below the clearance cylinder is
//! `rapid_clearance` at the rotation's line; an A word past the joint's range is `envelope` at
//! its line, naming A, on a copy of the library's 4-axis mill whose A axis is limited to ±360°
//! (built here, not in `machines/`: the library's A turns without a limit). Each program is the
//! corpus program up to the line after the fault and its end, so the oracle sweeps one face of
//! six (D111). That the whole program passes is `corpus_tests::goldens_match`'s.

use crate::load;
use crate::pipeline;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;

/// The corpus machine whose A axis the second fault limits.
const MACHINE: &str = "generic-linuxcnc-4axis-400x300";
/// The A range of the limited copy, degrees.
const A_LIMIT: f64 = 360.0;

/// The hex bar's posted program (one file, T1) and the oracle's input for it, on the corpus
/// machines changed by `edit`.
fn hex_bar(edit: impl Fn(&mut pathcraft_job::Machine)) -> (ProgramFile, VerifyInput) {
    let mut ctx = crate::corpus_tests::ctx();
    if let Some(m) = ctx.machines.get_mut(MACHINE) {
        edit(m);
    }
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("corpus/49-hex-bar/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap().clone();
    let (posted, _) = pipeline::post_mapped(&loaded, &machine, &g).unwrap();
    let (input, _) = pipeline::verify_input_for(
        &ctx,
        &loaded,
        &machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    assert_eq!(posted.files.len(), 1, "one tool, one file");
    let f = &posted.files[0];
    let file = ProgramFile {
        name: "T1".to_owned(),
        text: f.text.clone().into_bytes(),
        tool: Some(f.tool),
    };
    (file, input)
}

/// `lines` up to and including line index `last`, then the program's end.
fn cut_after(lines: &[String], last: usize) -> String {
    let mut out: Vec<String> = lines.iter().take(last + 1).cloned().collect();
    out.extend(["M5".to_owned(), "M30".to_owned()]);
    let mut text = out.join("\n");
    text.push('\n');
    text
}

fn verify(file: &ProgramFile, text: String, input: &VerifyInput) -> Report {
    let f = ProgramFile {
        text: text.into_bytes(),
        ..file.clone()
    };
    pathcraft_oracle::verify_sequence(&[f], input)
}

fn blocks(r: &Report) -> Vec<String> {
    r.blocking()
        .map(|f| format!("{} line {}: {}", f.code, f.line, f.message))
        .collect()
}

/// The index of the program's first index rotation away from 0 (`G0 A60`) and the height of
/// the retract before it (the clearance cylinder's tangent height in that frame).
fn first_rotation(lines: &[String]) -> (usize, f64) {
    let i = lines.iter().position(|l| l == "G0 A60").expect("G0 A60");
    let safe = lines[..i]
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("G0 Z"))
        .and_then(|z| z.parse::<f64>().ok())
        .expect("a retract before the rotation");
    (i, safe)
}

/// The exit criterion's first fault: the tool lowered into the clearance cylinder (between the
/// round stock's radius and the cylinder's tangent height) before the bar turns from
/// 0° to 60° is `rapid_clearance` at the rotation's line, and nowhere else; at the tangent
/// height the same prefix passes. The lowering itself, an approach along the tool axis above
/// the stock, is no fault.
#[test]
fn a_rotation_below_the_clearance_cylinder_is_blocked_at_its_line() {
    let (file, input) = hex_bar(|_| {});
    let text = String::from_utf8(file.text.clone()).unwrap();
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (i, safe) = first_rotation(&lines);
    let ok = verify(&file, cut_after(&lines, i), &input);
    assert!(ok.pass, "{:?}", blocks(&ok));
    // The round stock's radius, from the job.
    let job: serde_json::Value = serde_json::from_slice(
        &std::fs::read(crate::corpus_tests::root().join("corpus/49-hex-bar/job.json")).unwrap(),
    )
    .unwrap();
    let radius = job["setups"][0]["stock"]["shape"]["cylinder"]["radius"]
        .as_f64()
        .unwrap();
    assert!(radius < safe);
    let low = (radius + safe) / 2.0;
    let mut faulty = lines.clone();
    faulty.insert(
        i,
        format!("G0 Z{}", pathcraft_post::fmt_fixed(low, 3).unwrap()),
    );
    let r = verify(&file, cut_after(&faulty, i + 1), &input);
    assert!(!r.pass);
    let found: Vec<_> = r.blocking().collect();
    assert_eq!(found.len(), 1, "{:?}", blocks(&r));
    assert_eq!(found[0].code, pathcraft_oracle::code::RAPID_CLEARANCE);
    // The rotation's line, 1-based, after the inserted line.
    assert_eq!(found[0].line, i + 2, "{:?}", blocks(&r));
}

/// The exit criterion's second fault: on a copy of the machine whose A axis is limited to
/// ±360°, the first rotation written as `G0 A420` (60° plus a turn) is `envelope` at its line,
/// naming A, and nowhere else; as written (`G0 A60`) the same prefix passes there.
#[test]
fn a_outside_its_range_is_envelope_at_its_line() {
    let limit = |m: &mut pathcraft_job::Machine| {
        for a in &mut m.axes {
            if let pathcraft_job::Axis::Rotary { range, .. } = a {
                *range = pathcraft_job::RotaryRange::Limited {
                    min: -A_LIMIT,
                    max: A_LIMIT,
                };
            }
        }
    };
    let (file, input) = hex_bar(limit);
    let text = String::from_utf8(file.text.clone()).unwrap();
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (i, _) = first_rotation(&lines);
    let ok = verify(&file, cut_after(&lines, i), &input);
    assert!(ok.pass, "{:?}", blocks(&ok));
    let mut faulty = lines.clone();
    faulty[i] = "G0 A420".to_owned();
    let r = verify(&file, cut_after(&faulty, i), &input);
    assert!(!r.pass);
    let found: Vec<_> = r.blocking().collect();
    assert_eq!(found.len(), 1, "{:?}", blocks(&r));
    assert_eq!(found[0].code, pathcraft_oracle::code::ENVELOPE);
    assert_eq!(found[0].line, i + 1, "{:?}", blocks(&r));
    assert!(found[0].message.contains('A'), "{}", found[0].message);
    assert!(found[0].message.contains("420"), "{}", found[0].message);
}

/// The rotary parts' skip reason holds: on the corpus's other dialects (GRBL 1.1, FluidNC,
/// Smoothieware)
/// every rotary part's job stops at the post, whose dialect writes no rotary words, and writes
/// nothing.
#[test]
fn every_rotary_part_stops_at_a_post_without_rotary_words() {
    let parts = crate::corpus_tests::rotary_entries();
    assert!(parts.len() >= 2);
    for (name, _) in parts {
        for dialect in ["grbl-1.1", "fluidnc", "smoothieware"] {
            let mut ctx = crate::corpus_tests::ctx();
            if let Some(m) = ctx.machines.get_mut(MACHINE) {
                // As the corpus moves a machine onto another dialect (`corpus_tests::ctx_on`).
                m.controller.dialect = dialect.to_owned();
                if let Some(a) = pathcraft_post::dialects::default_arc_tolerance_mm(dialect) {
                    m.controller.arc_tolerance_mm.get_or_insert(a);
                }
            }
            let loaded = load::load_job(
                &ctx,
                &load::JobSource {
                    path: Some(format!("corpus/{name}/job.json")),
                    job: None,
                    session: false,
                },
            )
            .unwrap();
            let g = pipeline::generate(&ctx, &loaded, None).unwrap();
            let machine = pipeline::machine(&ctx, &loaded).unwrap().clone();
            let e = pipeline::post_mapped(&loaded, &machine, &g)
                .err()
                .unwrap_or_else(|| panic!("{name} on {dialect}: posted"));
            assert_eq!(
                e.code,
                crate::code::UNSUPPORTED,
                "{name} on {dialect}: {e:?}"
            );
        }
    }
}

/// M6's round trip over every rotary corpus program, in place of the shared read-back test
/// (`corpus_tests::posted_programs_read_back_as_their_ir`, which reads 3 axes): each move and
/// reorientation of the IR, posted, read back and turned into a pose by the oracle's
/// kinematics, agrees with the IR within the rounding of the written words, is read back as
/// the kind of move it is (a rapid and a reorientation as `G0`, a feed at its feed), and every
/// one is matched or wrote no line (`rotary_tests::round_trip`, M6.14).
#[test]
fn every_rotary_corpus_program_reads_back_as_its_ir() {
    let parts = crate::corpus_tests::rotary_entries();
    assert!(parts.len() >= 2);
    for (name, files) in parts {
        let moves = crate::rotary_tests::round_trip(&files);
        assert!(moves > 10, "{name}: {moves} moves");
    }
}

/// M7.10: a program with a Simultaneous block is judged on the setup's kinematic chain
/// (`ir::validate_on_chain`), on the hex bar's rotary setup. A rigid turn about +Y is valid
/// geometry, which `ir::validate` accepts, and a turn the machine's A axis (about X) cannot
/// make, which only the chain's check refuses; without a machine the block is not judged.
#[test]
fn a_simultaneous_program_is_judged_on_the_setups_chain() {
    use pathcraft_geom::Pose;
    use pathcraft_geom::UnitVec3;
    use pathcraft_geom::Vec3;
    use pathcraft_ir::AxisMode;
    use pathcraft_ir::Block;
    use pathcraft_ir::Item;
    use pathcraft_ir::Move;
    use pathcraft_ir::MoveKind;
    use pathcraft_ir::OpRef;
    use pathcraft_ir::Program;
    use pathcraft_ir::Shape;
    use pathcraft_ir::SpindleDir;

    let ctx = crate::corpus_tests::ctx();
    let loaded = load::load_job(
        &ctx,
        &load::JobSource {
            path: Some("corpus/49-hex-bar/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap();
    let g = pipeline::generate(&ctx, &loaded, None).unwrap();
    let machine = pipeline::machine(&ctx, &loaded).unwrap().clone();
    let setup = &loaded.job.setups[g.setup_index];
    let s = g.start.p;
    let program = |items: Vec<Item>| Program {
        setup: setup.id.clone(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Simultaneous,
            items,
        }],
    };
    let mut items = vec![
        Item::ToolChange {
            tool: "t1".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
    ];
    // Valid: a move that keeps the axis.
    items.push(Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Line,
        to: Pose::new(s + Vec3::new(10.0, 0.0, 0.0), g.start.axis),
        hint: vec![],
    }));
    let valid = program(items.clone());
    pipeline::validate_program(&valid, g.start, Some(&machine), setup).unwrap();
    // A quarter turn about +Y through the origin, the tool axis turning with the tip.
    let from = s + Vec3::new(10.0, 0.0, 0.0);
    items.push(Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::Y,
            ccw: true,
            turns: 0,
        },
        to: Pose::new(Vec3::new(from.z, from.y, -from.x), UnitVec3::X),
        hint: vec![],
    }));
    let turning = program(items);
    pathcraft_ir::validate(&turning, g.start).unwrap();
    let e = pipeline::validate_program(&turning, g.start, Some(&machine), setup).unwrap_err();
    assert_eq!(e.code, crate::code::INVALID_TOOLPATH, "{e:?}");
    assert_eq!(e.diagnostics.len(), 1, "{e:?}");
    let e = pipeline::validate_program(&valid, g.start, None, setup).unwrap_err();
    assert_eq!(e.code, crate::code::UNSUPPORTED_AXIS_MODE, "{e:?}");
}

/// M7.10's simultaneous golden (`crates/post/tests/golden/linuxcnc/simultaneous-wrapped-slots.nc`)
/// verified by the oracle, so a change to it is gated: the hex bar's rotary setup on the
/// corpus's 4-axis LinuxCNC machine (A about -X, as the golden's machine), with the stock and
/// clearance the golden was written for: round stock of radius 26 from x 5 to 50 on the A axis,
/// the clearance cylinder at radius 30, the program starting on it above the origin. The part
/// (the hex bar, within radius 4.1) lies inside the slots' floor at radius 24, so nothing may
/// gouge; the slots leave stock the part does not ask for (`unexpected_leftover` warnings).
/// No finding blocks: the turns on the clearance cylinder (`G0 X.. A..`, one line each), the
/// cuts at A 0, 90 and 540 (written A540 for 540.0004°) and the unwrapped words included.
#[test]
fn the_simultaneous_golden_passes_the_oracle() {
    let (file, input) = golden_input();
    let text = include_str!("../../post/tests/golden/linuxcnc/simultaneous-wrapped-slots.nc");
    let report = verify(&file, text.to_owned(), &input);
    assert!(blocks(&report).is_empty(), "{:?}", blocks(&report));
    assert!(text.contains("\nG0 X20 A90\n") && text.contains("\nG0 X15 A450\n"));
}

/// Oracle issue #160: a retract along the tool axis over the stock at an angle other than a
/// multiple of 90° is blocked as a rapid across the part, since the oracle compares the
/// retract's distance from the tool axis, a round-off residual, with exactly 0. The golden with
/// its last slot at A450.5 instead of A540: its retract (`G0 Z30` at line 28) must pass once
/// #160 is fixed; un-ignore this test then.
#[test]
#[ignore = "oracle #160"]
fn a_retract_along_the_tool_axis_at_any_angle_passes_the_oracle() {
    let (file, input) = golden_input();
    let text = include_str!("../../post/tests/golden/linuxcnc/simultaneous-wrapped-slots.nc")
        .replace("\nG0 A540\n", "\nG0 A450.5\n");
    let report = verify(&file, text, &input);
    assert!(blocks(&report).is_empty(), "{:?}", blocks(&report));
}

/// M7.11's inverse-time golden (`crates/post/tests/golden/linuxcnc/simultaneous-inverse-time.nc`)
/// verified by the oracle on M7.10's golden's setup (`golden_input`) with the golden's own
/// stock, round of radius 12 from x 5 to 25: no finding blocks, the oracle reads each `G93`
/// line as inverse time, and the tip's average speed it reconstructs on each is the IR's feed
/// (300 and 200 mm/min: the helix and the turn) within 1 % (M7's exit criterion, on the
/// average, D156).
#[test]
fn the_inverse_time_golden_passes_the_oracle_at_the_irs_feeds() {
    use pathcraft_geom::UnitVec3;
    use pathcraft_geom::Vec3;
    use pathcraft_oracle::StockShape;

    let (file, mut input) = golden_input();
    input.stock = StockShape::Cylinder {
        base: Vec3::new(5.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 12.0,
        length: 20.0,
    };
    // A 1 mm cell (D111, a quick test): the oracle sweeps a turning feed move in pieces of
    // cell / 20, so the cost grows with the cube of the cell's inverse; at 1 mm the program's
    // 180° of turning feed moves take about 11 s in a debug build (78 s at 0.5 mm, the cell of
    // the oracle's own tests, `oracle/tests/rotary_feed.rs`; over half an hour at the owner's
    // 0.05 mm). The tip speeds do not depend on the cell: the oracle reads them from the joints.
    input.resolution.cell = 1.0;
    let text = include_str!("../../post/tests/golden/linuxcnc/simultaneous-inverse-time.nc");
    let report = verify(&file, text.to_owned(), &input);
    assert!(blocks(&report).is_empty(), "{:?}", blocks(&report));
    let speeds: Vec<f64> = report
        .motion
        .iter()
        .filter(|r| r.feed_mode == "inverse_time")
        .map(|r| r.tip_speed_mm_min)
        .collect();
    assert_eq!(speeds.len(), 2, "{:?}", report.motion);
    for (speed, f) in speeds.iter().zip([300.0, 200.0]) {
        assert!((speed - f).abs() <= 0.01 * f, "{speed} for {f}");
    }
}

/// The oracle's input for M7.10's and M7.11's simultaneous goldens (above).
fn golden_input() -> (ProgramFile, VerifyInput) {
    use pathcraft_geom::UnitVec3;
    use pathcraft_geom::Vec3;
    use pathcraft_oracle::Clearance;
    use pathcraft_oracle::StockShape;

    let (file, mut input) = hex_bar(|_| {});
    input.stock = StockShape::Cylinder {
        base: Vec3::new(5.0, 0.0, 0.0),
        axis: UnitVec3::X,
        radius: 26.0,
        length: 45.0,
    };
    let Clearance::Cylinder { radius, .. } = &mut input.expect.clearance else {
        panic!("a rotary setup has a clearance cylinder");
    };
    *radius = 30.0;
    input.start = Vec3::new(0.0, 0.0, 30.0);
    (file, input)
}
