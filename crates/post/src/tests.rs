use super::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::FeedClass;
use pathcraft_ir::Move;
use pathcraft_ir::OpRef;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn machine() -> Machine {
    Machine::from_json(MACHINE).unwrap()
}

fn at(x: f64, y: f64, z: f64) -> Pose {
    Pose::new(Vec3::new(x, y, z), UnitVec3::Z)
}

fn mv(kind: MoveKind, p: Pose) -> Item {
    Item::Move(Move {
        kind,
        shape: Shape::Line,
        to: p,
        hint: vec![],
    })
}

fn rapid(x: f64, y: f64, z: f64) -> Item {
    mv(MoveKind::Rapid, at(x, y, z))
}

fn feed(f: f64, x: f64, y: f64, z: f64) -> Item {
    mv(
        MoveKind::Feed {
            f,
            class: FeedClass::Cut,
        },
        at(x, y, z),
    )
}

fn program(items: Vec<Item>) -> Program {
    Program {
        setup: "top".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        }],
    }
}

fn head(number: u32) -> Vec<Item> {
    vec![
        Item::ToolChange {
            tool: format!("t{number}"),
            number,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
        Item::Dwell { seconds: 3.0 },
    ]
}

fn run(p: &Program, m: &Machine, d: &Dialect) -> Result<Vec<PostedFile>, PostError> {
    let names = BTreeMap::from([
        (1, "6 mm flat (2F)".to_owned()),
        (2, "3 mm flat".to_owned()),
    ]);
    post(&PostInput {
        program: p,
        start: at(0.0, 0.0, 5.0),
        safe_z: 5.0,
        machine: m,
        workholding: &pathcraft_job::Workholding::Table,
        dialect: d,
        wcs: WcsRegister::G54,
        job_name: "block",
        tool_names: &names,
        keep_down: false,
    })
}

fn grbl() -> Dialect {
    dialects::grbl_1_1()
}

fn small() -> Program {
    let mut items = head(1);
    items.extend([
        rapid(-4.0, 3.0, 5.0),
        rapid(-4.0, 3.0, 1.0),
        mv(
            MoveKind::Feed {
                f: 300.0,
                class: FeedClass::Plunge,
            },
            at(-4.0, 3.0, -1.0),
        ),
        feed(1200.0, 14.0, 3.0, -1.0),
        feed(1200.0, 14.0, 6.6, -1.0),
        feed(1200.0, -4.0, 6.6, -1.0),
        rapid(-4.0, 6.6, 5.0),
        Item::Spindle {
            rpm: 0.0,
            dir: SpindleDir::Off,
        },
    ]);
    program(items)
}

/// The whole file, byte for byte (a golden in miniature; full goldens arrive with M0.11).
#[test]
fn a_small_program_posts_exactly() {
    let files = run(&small(), &machine(), &grbl()).unwrap();
    assert_eq!(files.len(), 1);
    let want = "\
(PathCraft job: block)
(Tool T1: 6 mm flat _2F_)
(Load this tool, then set Z zero for it before running)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X-4 Y3
G0 Z1
G1 Z-1 F300
G1 X14 F1200
G1 Y6.6
G1 X-4
G0 Z5
M5
M9
M30
";
    assert_eq!(files[0].text, want);
}

/// The postamble stops a running spindle and retracts from below the clearance height when
/// the program did not (a program from elsewhere than the pipeline), and writes neither twice.
#[test]
fn the_postamble_stops_and_retracts_once() {
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 5.0), rapid(0.0, 0.0, 1.0)]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.ends_with("G0 Z1\nM5\nM9\nG0 Z5\nM30\n"), "{text}");
    let text = &run(&small(), &machine(), &grbl()).unwrap()[0].text;
    assert_eq!(text.matches("M5").count(), 1, "{text}");
    assert_eq!(text.matches("G0 Z5").count(), 2, "{text}");
}

#[test]
fn every_line_obeys_the_safe_subset() {
    let text = &run(&small(), &machine(), &grbl()).unwrap()[0].text;
    for line in text.lines() {
        assert!(line.len() <= 70, "{line}");
        assert!(line.is_ascii());
        assert!(
            !line.contains("G28")
                && !line.contains("G53")
                && !line.contains("G92")
                && !line.contains("G41")
        );
        // One motion word per line; a G0 never moves Z and XY together (architecture §3).
        if let Some(rest) = line.strip_prefix("G0 ") {
            assert!(
                !(rest.contains('Z') && (rest.contains('X') || rest.contains('Y'))),
                "{line}"
            );
        }
    }
    // The preamble comes before the first motion (golden rule 1).
    let first_motion = text
        .lines()
        .position(|l| l.starts_with("G0 ") || l.starts_with("G1 "))
        .unwrap();
    let pre: Vec<&str> = text.lines().take(first_motion).collect();
    for word in [
        "G21", "G17", "G90", "G91.1", "G94", "G40", "G80", "G49", "G54",
    ] {
        assert!(
            pre.iter().any(|l| l.split(' ').any(|w| w == word)),
            "{word} missing before motion"
        );
    }
}

#[test]
fn feeds_are_written_and_checked_as_rounded() {
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 1.0), feed(333.333, 10.0, 0.0, 1.0)]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G1 X10 F333.3\n"), "{text}");
    // max_cut 4000: 4000.04 rounds to 4000 and passes; 4000.06 rounds to 4000.1 and fails.
    for (f, ok) in [(4000.04, true), (4000.06, false)] {
        let mut items = head(1);
        items.extend([rapid(0.0, 0.0, 1.0), feed(f, 10.0, 0.0, 1.0)]);
        let r = run(&program(items), &machine(), &grbl());
        assert_eq!(r.is_ok(), ok, "{f}: {r:?}");
    }
    // A pure descent is limited by max_plunge (800), whatever its class says.
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 1.0), feed(900.0, 0.0, 0.0, -1.0)]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!(
        (e.code, e.op_id.as_deref(), e.block, e.item),
        ("feed_limit", Some("op-1"), Some(0), Some(4))
    );
}

#[test]
fn spindle_limits_and_directions_are_checked() {
    let mut p = small();
    p.blocks[0].items[1] = Item::Spindle {
        rpm: 30000.0,
        dir: SpindleDir::Cw,
    };
    assert_eq!(run(&p, &machine(), &grbl()).unwrap_err().code, "rpm_limit");
    p.blocks[0].items[1] = Item::Spindle {
        rpm: 18000.0,
        dir: SpindleDir::Ccw,
    };
    assert_eq!(
        run(&p, &machine(), &grbl()).unwrap_err().code,
        "unsupported"
    );
}

#[test]
fn the_envelope_is_checked_through_the_wcs_hint() {
    // G54 is at machine (150, 150, -40); X travel is 0..300, so X may reach 150 in the WCS.
    let mut items = head(1);
    items.extend([rapid(150.0, 0.0, 5.0)]);
    assert!(run(&program(items), &machine(), &grbl()).is_ok());
    let mut items = head(1);
    items.extend([rapid(150.5, 0.0, 5.0)]);
    assert_eq!(
        run(&program(items), &machine(), &grbl()).unwrap_err().code,
        "envelope"
    );
}

#[test]
fn unsupported_content_is_an_error_not_an_omission() {
    // A rapid cannot be an arc: G0 moves on straight lines.
    let arc = Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Arc {
            center: Vec3::new(5.0, 0.0, 5.0),
            normal: UnitVec3::Z,
            ccw: true,
            turns: 0,
        },
        to: at(10.0, 0.0, 5.0),
        hint: vec![],
    });
    let mut items = head(1);
    items.push(arc);
    assert_eq!(
        run(&program(items), &machine(), &grbl()).unwrap_err().code,
        "unsupported"
    );
    let mut items = head(1);
    items.push(Item::Pause {
        reason: "check".into(),
    });
    assert_eq!(
        run(&program(items), &machine(), &grbl()).unwrap_err().code,
        "unsupported"
    );
    let mut items = head(1);
    items.push(mv(
        MoveKind::Rapid,
        Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::X),
    ));
    assert_eq!(
        run(&program(items), &machine(), &grbl()).unwrap_err().code,
        "unsupported_axis_mode"
    );
    let mut m = machine();
    m.tool_change.procedure = ToolChangeProcedure::M6;
    assert_eq!(run(&small(), &m, &grbl()).unwrap_err().code, "machine");
}

/// `kin::ik` solves one part-side rotary joint (M6.4), but no dialect writes a rotary word yet:
/// a program for a rotary machine whose move needs another angle is still refused, and the
/// writer's `ik` refuses a solution that turns the joint, never writing its X, Y and Z alone.
#[test]
fn a_move_that_turns_a_rotary_joint_is_refused() {
    let mut m = machine();
    m.axes.push(pathcraft_job::Axis::Rotary {
        name: "A".into(),
        dir: [1.0, 0.0, 0.0],
        pivot: [150.0, 150.0, -40.0],
        range: pathcraft_job::RotaryRange::Continuous(pathcraft_job::Continuous::Continuous),
        max_feed: 7200.0,
        max_accel: 3600.0,
        removable: false,
        body: None,
    });
    m.kinematics.part_side = vec!["A".into()];
    let mut items = head(1);
    items.push(mv(
        MoveKind::Rapid,
        Pose::new(Vec3::new(0.0, 10.0, 0.0), UnitVec3::Y),
    ));
    assert_eq!(
        run(&program(items), &m, &grbl()).unwrap_err().code,
        "unsupported_axis_mode"
    );

    let chain = m.chain(Some([150.0, 150.0, -40.0])).unwrap();
    let d = grbl();
    let c = MoveCtx {
        d: &d,
        m: &m,
        chain: &chain,
        ix: 0,
        iy: 1,
        iz: 2,
        k: 1.0,
        dec: 3,
        feed_dec: 1,
        safe_z: 5.0,
        keep_down: false,
        rotary: None,
    };
    let prev = Joints(vec![0.0; 4]);
    // The same angle: written as before.
    assert!(c.ik(at(1.0, 2.0, 3.0), &prev, &[]).is_ok());
    // A quarter turn, and a whole turn by hint: refused.
    let tilted = Pose::new(Vec3::new(0.0, 10.0, 0.0), UnitVec3::Y);
    let turn = 2.0 * pathcraft_geom::m::PI;
    for (to, hints) in [(tilted, vec![]), (at(1.0, 2.0, 3.0), vec![(3, turn)])] {
        let e = c.ik(to, &prev, &hints).unwrap_err();
        assert_eq!(e.code, "unsupported_axis_mode");
        assert!(e.message.contains("turns a rotary joint"), "{}", e.message);
    }
    // An axis no angle reaches.
    let e = c
        .ik(Pose::new(Vec3::ZERO, UnitVec3::X), &prev, &[])
        .unwrap_err();
    assert_eq!(e.code, "unsupported_axis_mode");
}

/// `ir::validate` accepts Indexed blocks (M6.5), but no dialect writes a rotation yet: the post
/// still refuses the reorientation, with the machine's rotary joints known to the IR check.
#[test]
fn an_indexed_block_is_refused_at_its_reorientation() {
    let mut items = head(1);
    items.push(Item::Reorient {
        axis: UnitVec3::Y,
        hint: vec![],
        to: Vec3::new(0.0, 30.0, 0.0),
    });
    let mut p = program(items);
    p.blocks[0].axis_mode = AxisMode::Indexed;
    assert_eq!(
        run(&p, &machine(), &grbl()).unwrap_err().code,
        "unsupported_axis_mode"
    );
    // A hint for a joint the machine lacks is not valid IR.
    p.blocks[0].items.pop();
    p.blocks[0].items.push(Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Line,
        to: at(0.0, 0.0, 5.0),
        hint: vec![pathcraft_ir::JointHint {
            joint: "A".into(),
            deg: 90.0,
        }],
    }));
    assert_eq!(run(&p, &machine(), &grbl()).unwrap_err().code, "invalid_ir");
}

/// A Simultaneous block whose axis does not turn is written as a Fixed one is, on any machine
/// (M7.10); one the machine's chain cannot follow is refused by `ir::validate_on_chain`, before
/// anything is written.
#[test]
fn a_simultaneous_block_is_judged_on_the_machines_chain() {
    let mut items = head(1);
    items.extend([rapid(10.0, 0.0, 5.0), feed(500.0, 10.0, 0.0, 1.0)]);
    let mut p = program(items.clone());
    let fixed = run(&p, &machine(), &grbl()).unwrap();
    p.blocks[0].axis_mode = AxisMode::Simultaneous;
    assert_eq!(run(&p, &machine(), &grbl()).unwrap(), fixed);
    // A tool axis a 3-axis machine cannot reach: the chain's check names it.
    p.blocks[0].items.push(mv(
        MoveKind::Rapid,
        Pose::new(Vec3::new(10.0, 0.0, 5.0), UnitVec3::Y),
    ));
    let e = run(&p, &machine(), &grbl()).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
    assert!(e.message.contains("cannot reach the pose"), "{}", e.message);
    // An invalid one is invalid IR first.
    p.blocks[0].items.pop();
    p.blocks[0].items.push(Item::Move(Move {
        kind: MoveKind::Rapid,
        shape: Shape::Line,
        to: at(f64::NAN, 0.0, 5.0),
        hint: vec![],
    }));
    assert_eq!(run(&p, &machine(), &grbl()).unwrap_err().code, "invalid_ir");
}

#[test]
fn split_files_give_one_file_per_tool() {
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        Item::ToolChange {
            tool: "t2".into(),
            number: 2,
        },
    ]);
    items.extend([
        Item::Spindle {
            rpm: 20000.0,
            dir: SpindleDir::Cw,
        },
        rapid(20.0, 0.0, 5.0),
    ]);
    let files = run(&program(items), &machine(), &grbl()).unwrap();
    assert_eq!(files.iter().map(|f| f.tool).collect::<Vec<_>>(), [1, 2]);
    // Each file stops its spindle and ends at the clearance height, each once: the tool is
    // already there, so no second retract.
    for (f, last) in files.iter().zip(["G0 X10 Y0", "G0 X20 Y0"]) {
        assert!(
            f.text.contains("G21\n") && f.text.ends_with(&format!("{last}\nM5\nM9\nM30\n")),
            "{}",
            f.text
        );
        assert_eq!(f.text.matches("M5").count(), 1, "{}", f.text);
    }
    assert!(files[1].text.contains("(Tool T2: 3 mm flat)"));
    // The second file starts at the clearance surface and writes every axis it moves.
    assert!(
        files[1].text.contains("G54\nG0 Z5\nM3 S20000\nG0 X20 Y0\n"),
        "{}",
        files[1].text
    );
}

#[test]
fn inch_output_converts_every_length_and_feed() {
    let mut d = grbl();
    d.units = Units::Inch;
    let mut items = head(1);
    items.extend([rapid(25.4, 12.7, 5.0), feed(254.0, 50.8, 12.7, 5.0)]);
    let text = &run(&program(items), &machine(), &d).unwrap()[0].text;
    assert!(text.contains("G20\n"));
    assert!(text.contains("G0 Z0.1969\n"));
    assert!(text.contains("G0 X1 Y0.5\n"));
    assert!(text.contains("G1 X2 F10\n"));
}

#[test]
fn a_move_that_rounds_away_does_not_swallow_its_feed() {
    // The F300 move rounds to no change at 3 decimals and is not written; the next F300 move
    // must still write F300, or the controller would cut it at F500.
    let mut items = head(1);
    items.extend([
        rapid(10.0, 10.0, 5.0),
        rapid(10.0, 10.0, 1.0),
        feed(500.0, 10.0, 10.0, -1.0),
        feed(300.0, 10.0, 10.0, -1.0002),
        feed(300.0, 20.0, 10.0, -1.0002),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    let cuts: Vec<&str> = text.lines().filter(|l| l.starts_with("G1 ")).collect();
    assert_eq!(cuts, ["G1 Z-1 F500", "G1 X20 F300"], "{text}");
}

#[test]
fn a_feed_word_is_written_only_when_the_written_feed_changes() {
    // Feed modulation gives neighbouring moves their own feeds: F is written where the
    // formatted feed changes, and not where two feeds format alike (F1000 at one decimal).
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 1.0),
        feed(300.0, 0.0, 0.0, -1.0),
        feed(1000.0, 10.0, 0.0, -1.0),
        feed(1000.0, 20.0, 0.0, -1.0),
        feed(1000.02, 30.0, 0.0, -1.0),
        feed(1500.0, 40.0, 0.0, -1.0),
        feed(750.0, 50.0, 0.0, -1.0),
        feed(750.0, 60.0, 0.0, -1.0),
        feed(1000.0, 70.0, 0.0, -1.0),
        rapid(70.0, 0.0, 5.0),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    let cuts: Vec<&str> = text.lines().filter(|l| l.starts_with("G1 ")).collect();
    assert_eq!(
        cuts,
        [
            "G1 Z-1 F300",
            "G1 X10 F1000",
            "G1 X20",
            "G1 X30",
            "G1 X40 F1500",
            "G1 X50 F750",
            "G1 X60",
            "G1 X70 F1000",
        ],
        "{text}"
    );
}

#[test]
fn comments_are_sanitised_and_fit_the_line() {
    let mut items = head(1);
    items.push(Item::Comment(format!("über (nested) {}", "x".repeat(200))));
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    let line = text.lines().find(|l| l.starts_with("(_ber")).unwrap();
    assert_eq!(line.len(), 70);
    assert!(line.starts_with("(_ber _nested_ x") && line.ends_with(')'));
}

/// Facing from the strategy through linking to G-code: the whole chain, end to end.
#[test]
fn facing_end_to_end() {
    use pathcraft_geom::Aabb3;
    use pathcraft_job::Facing;
    use pathcraft_job::Feeds;
    use pathcraft_job::Heights;
    use pathcraft_job::Linking;
    use pathcraft_job::ToolAxis;
    use pathcraft_strategy::Context;
    use pathcraft_strategy::Strategy;
    let tool = pathcraft_tool::Tool {
        number: 1,
        name: "flat".into(),
        cutter: pathcraft_tool::Cutter::Flat { d: 6.0 },
        measured_d: None,
        flute_length: 20.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    };
    let ctx = Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool,
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(0.0, 0.0, -21.0),
            max: Vec3::new(100.0, 60.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(-1.0),
        heights: Heights::default(),
        safe_z: 5.0,
        planar: None,
        solid: None,
        select: Default::default(),
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        thread_faces: None,
        part_edges: None,
    };
    let f = Facing {
        stepover: 0.6,
        pattern: pathcraft_job::FacingPattern::Zigzag,
        angle: 0.0,
        overrun: None,
    };
    let plan = f.plan(&ctx).unwrap();
    let feeds = Feeds {
        rpm: 18000.0,
        cut: 1200.0,
        plunge: 300.0,
        ramp: None,
        lead: None,
    };
    let params = pathcraft_linking::LinkParams {
        op_pointer: ctx.op_pointer.clone(),
        clearance_pointer: format!("{}/clearance/plane/safe_z", ctx.setup_pointer),
        safe_z: 5.0,
        feeds,
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
    };
    let linked = pathcraft_linking::link(&plan.toolpath, &params, at(0.0, 0.0, 5.0)).unwrap();
    let mut items = head(1);
    items.extend(linked.items);
    items.push(Item::Spindle {
        rpm: 0.0,
        dir: SpindleDir::Off,
    });
    let files = run(&program(items), &machine(), &grbl()).unwrap();
    let text = &files[0].text;
    assert_eq!(text.lines().filter(|l| l.starts_with("G1 ")).count(), 32);
    assert!(
        text.contains("G1 Z-1 F300\nG1 X104 F1200\nG1 Y6.6\nG1 X-4\n"),
        "{text}"
    );
    // Deterministic: posting twice gives the same bytes; an empty program gives no file.
    let mut again = head(1);
    again.extend(
        pathcraft_linking::link(&plan.toolpath, &params, at(0.0, 0.0, 5.0))
            .unwrap()
            .items,
    );
    again.push(Item::Spindle {
        rpm: 0.0,
        dir: SpindleDir::Off,
    });
    assert_eq!(run(&program(again), &machine(), &grbl()).unwrap(), files);
    assert_eq!(run(&program(vec![]), &machine(), &grbl()).unwrap(), vec![]);
}

fn arc_to(f: f64, to: Pose, center: Vec3, normal: UnitVec3, ccw: bool, turns: u32) -> Item {
    Item::Move(Move {
        kind: MoveKind::Feed {
            f,
            class: FeedClass::Cut,
        },
        shape: Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        },
        to,
        hint: vec![],
    })
}

fn motion(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            ["G0 ", "G1 ", "G2 ", "G3 "]
                .iter()
                .any(|g| l.starts_with(g))
        })
        .collect()
}

#[test]
fn arcs_are_written_as_quarters_with_explicit_i_and_j() {
    let c = Vec3::new(10.0, 5.0, -1.0);
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        feed(300.0, 10.0, 0.0, -1.0),
        // Half a turn counter-clockwise about (10, 5), then back counter-clockwise about -Z.
        arc_to(800.0, at(10.0, 10.0, -1.0), c, UnitVec3::Z, true, 0),
        arc_to(800.0, at(10.0, 0.0, -1.0), c, -UnitVec3::Z, true, 0),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert_eq!(
        motion(text)[3..],
        [
            "G3 X15 Y5 I0 J5 F800",
            "G3 X10 Y10 I-5 J0",
            "G2 X15 Y5 I0 J-5",
            "G2 X10 Y0 I-5 J0",
            "G0 Z5",
        ],
        "{text}"
    );
}

#[test]
fn a_helix_of_two_turns_is_eight_pieces_without_a_p_word() {
    let mut items = head(1);
    items.extend([
        rapid(12.0, 5.0, 5.0),
        feed(300.0, 12.0, 5.0, 0.0),
        arc_to(
            500.0,
            at(12.0, 5.0, -2.0),
            Vec3::new(10.0, 5.0, 0.0),
            UnitVec3::Z,
            true,
            1,
        ),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    let arcs: Vec<&str> = motion(text)
        .into_iter()
        .filter(|l| l.starts_with("G3"))
        .collect();
    assert_eq!(arcs.len(), 8, "{text}");
    assert_eq!(arcs[0], "G3 X10 Y7 Z-0.25 I-2 J0 F500");
    assert_eq!(arcs[7], "G3 X12 Y5 Z-2 I0 J2");
    assert!(motion(text).iter().all(|l| !l.contains(" P")), "{text}");
}

/// Off-grid arcs: every written piece keeps its radii within 0.001 mm (gcode.md §1), so the
/// GRBL arc check after rounding passes, and stays on the IR's radius within the rounding band.
#[test]
fn written_arcs_agree_on_their_radius_after_rounding() {
    let mut items = head(1);
    let c = Vec3::new(3.14259, 2.71728, -1.0);
    let r = 7.123_456_7;
    let p0 = Vec3::new(c.x + r, c.y, -1.0);
    items.extend([rapid(p0.x, p0.y, 5.0), feed(300.0, p0.x, p0.y, -1.0)]);
    let mut a: f64 = 0.0;
    for k in 0..12 {
        a += 0.4 + 0.1 * f64::from(k);
        let (s, co) = (pathcraft_geom::m::sin(a), pathcraft_geom::m::cos(a));
        items.push(arc_to(
            900.0,
            at(c.x + r * co, c.y + r * s, -1.0),
            c,
            UnitVec3::Z,
            true,
            0,
        ));
    }
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    let (mut x, mut y) = (0.0, 0.0);
    let mut arcs = 0;
    for l in motion(text) {
        let word = |c: char| {
            l.split(' ')
                .find(|w| w.starts_with(c))
                .map(|w| w[1..].parse::<f64>().unwrap())
        };
        let (nx, ny) = (word('X').unwrap_or(x), word('Y').unwrap_or(y));
        if l.starts_with("G2") || l.starts_with("G3") {
            let (cx, cy) = (x + word('I').unwrap(), y + word('J').unwrap());
            let r0 = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
            let r1 = ((nx - cx) * (nx - cx) + (ny - cy) * (ny - cy)).sqrt();
            assert!((r0 - r1).abs() <= 0.001 + 1e-9, "{l}: {r0} vs {r1}");
            // The written path (radius linear from r0 to r1, as the oracle reads it) stays
            // within 0.001 mm (WALL_MARGIN) of the IR's circle; the written centre may move to
            // make up for the rounded ends.
            let a0 = pathcraft_geom::m::atan2(y - cy, x - cx);
            let a1 = pathcraft_geom::m::atan2(ny - cy, nx - cx);
            let sweep = (a1 - a0).rem_euclid(2.0 * pathcraft_geom::m::PI);
            for k in 0..=100 {
                let t = f64::from(k) / 100.0;
                let (aa, rr) = (a0 + sweep * t, r0 + (r1 - r0) * t);
                let (px, py) = (
                    cx + rr * pathcraft_geom::m::cos(aa),
                    cy + rr * pathcraft_geom::m::sin(aa),
                );
                let d = ((px - c.x) * (px - c.x) + (py - c.y) * (py - c.y)).sqrt() - r;
                assert!(d.abs() < 0.001, "{l}: {d} off the circle at {t}");
            }
            arcs += 1;
        }
        (x, y) = (nx, ny);
    }
    assert!(arcs >= 12, "{text}");
}

#[test]
fn arcs_become_chords_where_the_dialect_or_radius_asks_for_it() {
    let prog = |r: f64| {
        let mut items = head(1);
        items.extend([
            rapid(10.0 + r, 5.0, 5.0),
            feed(300.0, 10.0 + r, 5.0, -1.0),
            arc_to(
                800.0,
                at(10.0 - r, 5.0, -1.0),
                Vec3::new(10.0, 5.0, -1.0),
                UnitVec3::Z,
                true,
                0,
            ),
        ]);
        program(items)
    };
    let mut no_arcs = grbl();
    no_arcs.arcs = false;
    for (r, d) in [(5.0, &no_arcs), (0.03, &grbl())] {
        let text = &run(&prog(r), &machine(), d).unwrap()[0].text;
        assert!(
            motion(text)
                .iter()
                .all(|l| !l.starts_with("G2") && !l.starts_with("G3")),
            "{text}"
        );
        // Every chord end lies on the circle, as rounded.
        let mut p = (10.0 + r, 5.0);
        let mut ends = Vec::new();
        for l in motion(text) {
            if !(l.starts_with("G1") && (l.contains('X') || l.contains('Y'))) {
                continue;
            }
            for w in l.split(' ') {
                match w.chars().next() {
                    Some('X') => p.0 = w[1..].parse().unwrap(),
                    Some('Y') => p.1 = w[1..].parse().unwrap(),
                    _ => {}
                }
            }
            ends.push(p);
        }
        assert!(ends.len() > 4, "{text}");
        for (x, y) in &ends {
            let e = (((x - 10.0) * (x - 10.0) + (y - 5.0) * (y - 5.0)).sqrt() - r).abs();
            assert!(e <= 0.0008, "({x}, {y}) is {e} off the circle");
        }
        assert_eq!(*ends.last().unwrap(), (10.0 - r, 5.0));
    }
}

#[test]
fn an_arc_bulging_past_the_travel_is_an_envelope_error() {
    // X may reach 150 in the WCS; both ends are inside, the arc passes X 151.
    let mut items = head(1);
    items.extend([
        rapid(140.0, -11.0, 5.0),
        feed(300.0, 140.0, -11.0, -1.0),
        arc_to(
            800.0,
            at(140.0, 11.0, -1.0),
            Vec3::new(140.0, 0.0, -1.0),
            UnitVec3::Z,
            true,
            0,
        ),
    ]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), ("envelope", Some(5)), "{e}");
}

#[test]
fn linuxcnc_sets_exact_path_in_its_preamble() {
    let d = dialects::by_id("linuxcnc").unwrap();
    let text = &run(&small(), &machine(), &d).unwrap()[0].text;
    assert!(
        text.contains("G21\nG17 G90 G91.1 G94\nG40 G80 G49\nG61\nG54\nG0 Z5\n"),
        "{text}"
    );
    // GRBL gets no G61 (D29).
    assert!(
        !run(&small(), &machine(), &grbl()).unwrap()[0]
            .text
            .contains("G61")
    );
}

/// A FluidNC machine: the router with FluidNC's controller and its `arc_tolerance_mm`.
fn fluidnc_machine(arc_tolerance_mm: Option<f64>) -> Machine {
    let mut m = machine();
    m.controller.dialect = "fluidnc".to_owned();
    m.controller.arc_tolerance_mm = arc_tolerance_mm;
    m
}

/// The whole FluidNC file, byte for byte: the preamble sets units, plane, distance mode, the
/// I/J mode (G91.1, never G90.1), the feed mode and the cancels, with no G61; the header names
/// the arc tolerance the machine states; the spindle starts with M3 and an S word.
#[test]
fn fluidnc_posts_a_small_program_exactly() {
    let d = dialects::by_id("fluidnc").unwrap();
    let files = run(&small(), &fluidnc_machine(Some(0.002)), &d).unwrap();
    assert_eq!(files.len(), 1);
    let want = "\
(PathCraft job: block)
(Tool T1: 6 mm flat _2F_)
(Load this tool, then set Z zero for it before running)
(Controller config: arc_tolerance_mm 0.002 or smaller)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
G4 P3
G0 X-4 Y3
G0 Z1
G1 Z-1 F300
G1 X14 F1200
G1 Y6.6
G1 X-4
G0 Z5
M5
M9
M30
";
    assert_eq!(files[0].text, want);
}

/// What `gcode::Profile::fluidnc` does not read is never written (gcode.md §2 items 12, 13):
/// no G90.1, G61, G61.1, G64, G95, G98/G99, M1, M60, no M6 (split files), no G53, no R word,
/// no P word on an arc, and no line above 70 characters. Arcs are G2/G3 with I and J.
#[test]
fn fluidnc_output_stays_inside_what_its_reader_profile_reads() {
    let d = dialects::fluidnc();
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        plunge(300.0, 10.0, 0.0, -1.0),
        arc_to(
            600.0,
            at(10.0, 0.0, -3.0),
            Vec3::new(0.0, 0.0, 0.0),
            UnitVec3::Z,
            true,
            1,
        ),
        rapid(10.0, 0.0, 5.0),
    ]);
    items.extend(head(2));
    items.extend([rapid(0.0, 0.0, 5.0), plunge(300.0, 0.0, 0.0, -1.0)]);
    let files = run(&program(items), &fluidnc_machine(Some(0.002)), &d).unwrap();
    // Two tools are two files: each starts its own spindle, and no M6 zeroes an S.
    assert_eq!(files.len(), 2);
    let mut arcs = 0;
    for f in &files {
        assert!(f.text.contains("\nM3 S18000\n"), "{}", f.text);
        for line in f.text.lines() {
            assert!(line.len() <= 70, "{line}");
            if line.starts_with('(') {
                assert!(!line.starts_with("(MSG"), "{line}");
                continue;
            }
            let words: Vec<&str> = line.split(' ').collect();
            for bad in [
                "G90.1", "G61", "G61.1", "G64", "G95", "G98", "G99", "M1", "M60", "M6", "G53",
                "G28", "G30", "G92", "G10", "G43", "G43.1",
            ] {
                assert!(!words.contains(&bad), "{bad} in `{line}`");
            }
            assert!(
                !words
                    .iter()
                    .any(|w| w.starts_with(['R', 'T', 'N', '$', '#', '%']))
            );
            if matches!(words.first(), Some(&"G2") | Some(&"G3")) {
                arcs += 1;
                assert!(words.iter().any(|w| w.starts_with('I')), "{line}");
                assert!(words.iter().any(|w| w.starts_with('J')), "{line}");
                assert!(!words.iter().any(|w| w.starts_with('P')), "{line}");
            }
        }
    }
    // A helix of two turns: eight quarter pieces.
    assert_eq!(arcs, 8);
}

/// D94: a FluidNC machine states its `arc_tolerance_mm`. Without it, or with a value FluidNC's
/// configuration cannot hold (0.001 to 1.0), nothing is posted; other dialects ask nothing.
#[test]
fn fluidnc_needs_the_machines_arc_tolerance() {
    let d = dialects::fluidnc();
    let e = run(&small(), &fluidnc_machine(None), &d).unwrap_err();
    assert_eq!(e.code, "machine", "{e}");
    assert!(e.message.contains("controller.arc_tolerance_mm"), "{e}");
    for bad in [0.0005, 1.5, 0.0, -0.002, f64::NAN, f64::INFINITY] {
        let e = run(&small(), &fluidnc_machine(Some(bad)), &d).unwrap_err();
        assert_eq!(e.code, "machine", "{bad}: {e}");
    }
    for ok in [0.001, 0.002, 0.01, 1.0] {
        let text = &run(&small(), &fluidnc_machine(Some(ok)), &d).unwrap()[0].text;
        assert!(
            text.contains(&format!(
                "(Controller config: arc_tolerance_mm {ok} or smaller)\nG21\n"
            )),
            "{text}"
        );
    }
    // GRBL and LinuxCNC have no such requirement and write no such comment, stated or not.
    for other in [grbl(), dialects::linuxcnc()] {
        for stated in [None, Some(0.002)] {
            let text = &run(&small(), &fluidnc_machine(stated), &other).unwrap()[0].text;
            assert!(!text.contains("arc_tolerance"), "{text}");
        }
    }
}

/// FluidNC's laser is a spindle type of its configuration, and the oracle has no FluidNC laser
/// profile: laser work is refused, never posted as spindle moves.
#[test]
fn fluidnc_refuses_laser_work() {
    let e = run(
        &laser_program(),
        &fluidnc_machine(Some(0.002)),
        &dialects::fluidnc(),
    )
    .unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("fluidnc has no laser output"), "{e}");
}

/// A stock Smoothieware machine: the router with Smoothieware's controller.
fn smoothieware_machine() -> Machine {
    let mut m = machine();
    m.controller.dialect = "smoothieware".to_owned();
    m
}

/// The whole stock Smoothieware file, byte for byte: `;` comments, a header saying the dialect
/// is not accepted on hardware (D100), the preamble `G21`, `G17 G90 G94`, the WCS with no
/// cancel line (D102), and a postamble that stops the spindle and coolant and retracts with no
/// program end word (D101).
#[test]
fn smoothieware_posts_a_small_program_exactly() {
    let d = dialects::by_id("smoothieware").unwrap();
    let files = run(&small(), &smoothieware_machine(), &d).unwrap();
    assert_eq!(files.len(), 1);
    let want = "\
; PathCraft job: block
; Tool T1: 6 mm flat _2F_
; Load this tool, then set Z zero for it before running
; Not accepted on hardware: written from Smoothieware's docs
; Controller config: grbl_mode true
G21
G17 G90 G94
G54
G0 Z5
M3 S18000
G4 P3
G0 X-4 Y3
G0 Z1
G1 Z-1 F300
G1 X14 F1200
G1 Y6.6
G1 X-4
G0 Z5
M5
M9
";
    assert_eq!(files[0].text, want);
}

/// What `gcode::Profile::smoothieware` does not read is never written (M1.19): no word it
/// refuses, no arc (arcs are chords, D100), no F on a G0 line, no `(` comment, no T, N, `%` or
/// lowercase word, no program end word (D101), and no line above 70 characters.
#[test]
fn smoothieware_output_stays_inside_what_its_reader_profile_reads() {
    let d = dialects::smoothieware();
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        plunge(300.0, 10.0, 0.0, -1.0),
        arc_to(
            600.0,
            at(10.0, 0.0, -3.0),
            Vec3::new(0.0, 0.0, 0.0),
            UnitVec3::Z,
            true,
            1,
        ),
        rapid(10.0, 0.0, 5.0),
    ]);
    items.extend(head(2));
    items.extend([rapid(0.0, 0.0, 5.0), plunge(300.0, 0.0, 0.0, -1.0)]);
    let files = run(&program(items), &smoothieware_machine(), &d).unwrap();
    assert_eq!(files.len(), 2);
    for f in &files {
        assert!(f.text.contains("\nM3 S18000\n"), "{}", f.text);
        // The postamble stops the spindle and coolant and ends at the clearance height, with no
        // end word (D101).
        assert!(f.text.contains("\nM5\nM9\n"), "{}", f.text);
        let last = f.text.lines().last().unwrap_or_default();
        assert!(last == "M9" || last == "G0 Z5", "{}", f.text);
        for line in f.text.lines() {
            assert!(line.len() <= 70, "{line}");
            assert!(!line.contains('('), "{line}");
            if line.starts_with("; ") {
                continue;
            }
            assert!(!line.contains(';'), "{line}");
            assert!(!line.chars().any(|c| c.is_ascii_lowercase()), "{line}");
            let words: Vec<&str> = line.split(' ').collect();
            for bad in [
                "G2", "G3", "G40", "G49", "G80", "G90.1", "G91.1", "G93", "G95", "G61", "G61.1",
                "G64", "G98", "G99", "G28", "G30", "G53", "G92", "G10", "G43", "M0", "M1", "M2",
                "M4", "M6", "M7", "M8", "M30", "M60",
            ] {
                assert!(!words.contains(&bad), "{bad} in `{line}`");
            }
            assert!(
                !words
                    .iter()
                    .any(|w| w.starts_with(['R', 'T', 'N', 'I', 'J', 'K', '$', '#', '%'])),
                "{line}"
            );
            if words.first() == Some(&"G0") {
                assert!(!words.iter().any(|w| w.starts_with('F')), "{line}");
            }
        }
    }
}

/// Stock Smoothieware lists no M4, M7 or M8 and no laser mode: a counter-clockwise spindle, a
/// coolant start or laser work is an error, never another word.
#[test]
fn smoothieware_refuses_what_it_does_not_document() {
    let d = dialects::smoothieware();
    let mut m = smoothieware_machine();
    m.spindle.directions = vec![
        pathcraft_job::SpindleDir::Cw,
        pathcraft_job::SpindleDir::Ccw,
    ];
    let mut p = small();
    p.blocks[0].items[1] = Item::Spindle {
        rpm: 18000.0,
        dir: SpindleDir::Ccw,
    };
    let e = run(&p, &m, &d).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("M4"), "{e}");
    // The same program posts M4 on a dialect that has it.
    let text = &run(&p, &m, &dialects::linuxcnc()).unwrap()[0].text;
    assert!(text.contains("\nM4 S18000\n"), "{text}");
    for (flood, mist) in [(true, false), (false, true)] {
        let mut p = small();
        p.blocks[0].items.insert(2, Item::Coolant { flood, mist });
        let e = run(&p, &smoothieware_machine(), &d).unwrap_err();
        assert_eq!(e.code, "unsupported", "{flood} {mist}: {e}");
    }
    let e = run(&laser_program(), &smoothieware_machine(), &d).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
}

/// B1 of #523's review: Smoothieware reads `G4 P` as seconds only in grbl mode (milliseconds
/// outside it), and the spin-up dwell is written that way, so every file names the setting it
/// relies on. Other dialects name none.
#[test]
fn smoothieware_names_grbl_mode_for_its_seconds_dwell() {
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 5.0),
        plunge(300.0, 0.0, 0.0, -1.0),
        rapid(0.0, 0.0, 5.0),
    ]);
    items.extend(head(2));
    items.extend([rapid(0.0, 0.0, 5.0)]);
    let files = run(
        &program(items),
        &smoothieware_machine(),
        &dialects::smoothieware(),
    )
    .unwrap();
    assert_eq!(files.len(), 2);
    for f in &files {
        let note = f.text.find("; Controller config: grbl_mode true\n");
        let first_code = f.text.find("\nG21\n");
        assert!(note.is_some() && note < first_code, "{}", f.text);
        // The machine's spin-up of 3 s, as `G4 P` in seconds: never S, never milliseconds.
        assert!(f.text.contains("\nM3 S18000\nG4 P3\n"), "{}", f.text);
    }
    for d in [grbl(), dialects::linuxcnc()] {
        let text = &run(&small(), &machine(), &d).unwrap()[0].text;
        assert!(!text.contains("Controller config"), "{}:\n{text}", d.id);
        assert!(d.config_note.is_none(), "{}", d.id);
    }
}

/// Stock Smoothieware has no M6: a machine that asks for M6 tool changes is refused before
/// anything is written, never posted as split files behind its back.
#[test]
fn smoothieware_refuses_a_machine_with_m6_tool_changes() {
    for procedure in [ToolChangeProcedure::M6, ToolChangeProcedure::M6ThenProbe] {
        let mut m = smoothieware_machine();
        m.tool_change.procedure = procedure;
        let e = run(&small(), &m, &dialects::smoothieware()).unwrap_err();
        assert_eq!(e.code, "machine", "{procedure:?}: {e}");
        assert!(e.message.contains("M6"), "{e}");
    }
}

/// A laser is armed with M4 (dynamic power): a dialect with a laser mode but no M4 refuses
/// laser work instead of writing a word it does not have.
#[test]
fn a_laser_needs_m4_to_be_armed() {
    let mut d = grbl();
    d.supports.m4 = false;
    let e = run(&laser_program(), &laser_machine(1000.0, 0.0, 1.0), &d).unwrap_err();
    assert_eq!(e.code, "unsupported", "{e}");
    assert!(e.message.contains("M4"), "{e}");
}

/// A laser file carries the dialect's header notes too: why it is not accepted on hardware and
/// the controller setting it relies on.
#[test]
fn a_laser_file_carries_the_dialects_header_notes() {
    let mut d = grbl();
    d.not_accepted = Some("Not accepted on hardware: test");
    d.config_note = Some("Controller config: test true");
    let files = run(&laser_program(), &laser_machine(1000.0, 0.0, 1.0), &d).unwrap();
    let text = &files[0].text;
    assert!(
        text.contains("(Not accepted on hardware: test)\n(Controller config: test true)\n"),
        "{text}"
    );
}

/// The words a dialect leaves out of its preamble and postamble are its own: the other
/// dialects keep `G94`, `G40 G80` and `M30` (D101, D102 change stock Smoothieware only).
#[test]
fn only_stock_smoothieware_drops_the_cancel_line_and_the_end_word() {
    for d in dialects::all() {
        let text = &run(&small(), &smoothieware_machine(), &d)
            .or_else(|_| {
                let mut m = machine();
                m.controller.arc_tolerance_mm = Some(0.002);
                run(&small(), &m, &d)
            })
            .unwrap()[0]
            .text;
        let stock = d.id == "smoothieware";
        assert_eq!(text.contains("\nG40 G80"), !stock, "{}:\n{text}", d.id);
        assert_eq!(text.ends_with("M30\n"), !stock, "{}:\n{text}", d.id);
        assert!(text.contains(" G94\n"), "{}:\n{text}", d.id);
        assert_eq!(d.not_accepted.is_some(), stock, "{}", d.id);
    }
}

/// The line map of `post_mapped` (the 3D view's picked segment shows its G-code line): every
/// item that wrote lines names exactly those lines, in order, across a tool change into a
/// second file; an item that wrote nothing has no entry; the files are `post`'s bytes.
#[test]
fn the_line_map_names_the_lines_each_item_wrote() {
    let c = Vec3::new(10.0, 5.0, -1.0);
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        feed(300.0, 10.0, 0.0, -1.0),
        arc_to(800.0, at(10.0, 10.0, -1.0), c, UnitVec3::Z, true, 0),
        // Rounds to no change: no lines, no entry.
        feed(300.0, 10.0, 10.000_01, -1.0),
        rapid(10.0, 10.0, 5.0),
        Item::ToolChange {
            tool: "t2".into(),
            number: 2,
        },
        Item::Spindle {
            rpm: 20000.0,
            dir: SpindleDir::Cw,
        },
        rapid(20.0, 0.0, 5.0),
        feed(300.0, 20.0, 0.0, -1.0),
    ]);
    let p = program(items);
    let names = BTreeMap::from([(1, "a".to_owned()), (2, "b".to_owned())]);
    let (m, d) = (machine(), grbl());
    let input = PostInput {
        program: &p,
        start: at(0.0, 0.0, 5.0),
        safe_z: 5.0,
        machine: &m,
        workholding: &pathcraft_job::Workholding::Table,
        dialect: &d,
        wcs: WcsRegister::G54,
        job_name: "map",
        tool_names: &names,
        keep_down: false,
    };
    let posted = post_mapped(&input).unwrap();
    assert_eq!(posted.files, post(&input).unwrap());
    assert_eq!(posted.files.len(), 2);
    let line =
        |file: usize, n: usize| -> &str { posted.files[file].text.lines().nth(n - 1).unwrap() };
    let of = |item: usize| posted.lines.iter().find(|l| l.item == item).copied();
    // The tool change writes the header, the preamble and the move to the clearance surface.
    let tc = of(0).unwrap();
    assert_eq!((tc.file, tc.first), (0, 1));
    assert_eq!(line(0, tc.first + tc.count - 1), "G0 Z5");
    let r = of(3).unwrap();
    assert_eq!((r.file, r.count), (0, 1));
    assert_eq!(line(0, r.first), "G0 X10 Y0");
    assert!(line(0, of(4).unwrap().first).starts_with("G1 Z-1"));
    let arc = of(5).unwrap();
    assert_eq!(arc.count, 2, "half a turn is two quarter arcs");
    assert!(line(0, arc.first).starts_with("G3 "));
    assert!(line(0, arc.first + 1).starts_with("G3 "));
    assert_eq!(of(6), None, "a move that rounds away writes nothing");
    // The second tool's items are in the second file, from its first line.
    let tc2 = of(8).unwrap();
    assert_eq!((tc2.file, tc2.first), (1, 1));
    assert_eq!(line(1, of(9).unwrap().first), "M3 S20000");
    assert!(line(1, of(10).unwrap().first).starts_with("G0 X20 Y0"));
    assert!(line(1, of(11).unwrap().first).starts_with("G1 Z-1"));
    // In order, never overlapping, inside the files.
    for w in posted.lines.windows(2) {
        let (a, b) = (w[0], w[1]);
        assert!((a.block, a.item) < (b.block, b.item));
        assert!(
            a.file < b.file || a.first + a.count <= b.first,
            "{a:?} {b:?}"
        );
    }
    for l in &posted.lines {
        assert!(l.first + l.count - 1 <= posted.files[l.file].text.lines().count());
    }
}

fn plunge(f: f64, x: f64, y: f64, z: f64) -> Item {
    mv(
        MoveKind::Feed {
            f,
            class: FeedClass::Plunge,
        },
        at(x, y, z),
    )
}

/// Every G0 line of `text` has X/Y words or a Z word, never both (gcode.md §1), and the first
/// motion line after the retract writes both X and Y and no Z.
fn assert_rapid_policy(text: &str) {
    let motion: Vec<&str> = text
        .lines()
        .filter(|l| {
            ["G0 ", "G1 ", "G2 ", "G3 "]
                .iter()
                .any(|g| l.starts_with(g))
        })
        .collect();
    for line in &motion {
        if let Some(rest) = line.strip_prefix("G0 ") {
            assert!(
                !(rest.contains('Z') && (rest.contains('X') || rest.contains('Y'))),
                "`{line}` in\n{text}"
            );
        }
    }
    // The retract, then (unless the file moves nowhere else) both XY words on a G0.
    assert!(
        motion.first().is_some_and(|l| l.starts_with("G0 Z")),
        "{text}"
    );
    if let Some(second) = motion.get(1).filter(|_| motion.len() > 2) {
        assert!(
            second.starts_with("G0 X") && second.contains(" Y") && !second.contains('Z'),
            "the first motion is `{second}` in\n{text}"
        );
    }
}

/// Regression (safety): a file does not know where the machine stands in XY. A first move that
/// descends where the program believes the tool already is (the first hole at the WCS origin)
/// was written `G0 X0 Y0 Z1`: one rapid in XY and Z below the clearance height. The file reaches
/// the XY at the clearance height first.
#[test]
fn the_first_move_of_a_file_reaches_its_xy_at_clearance_before_any_descent() {
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 1.0),
        plunge(300.0, 0.0, 0.0, -3.0),
        rapid(0.0, 0.0, 5.0),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(
        text.contains("G0 Z5\nM3 S18000\nG4 P3\nG0 X0 Y0\nG0 Z1\nG1 Z-3 F300\nG0 Z5\n"),
        "{text}"
    );
    assert_rapid_policy(text);
    // A first move that cuts (no rapid at all) is placed the same way.
    let mut items = head(1);
    items.push(feed(300.0, 0.0, 0.0, 4.0));
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G4 P3\nG0 X0 Y0\nG1 Z4 F300\n"), "{text}");
    // A first move that is the XY rapid writes both words, also the one that does not change.
    let mut items = head(1);
    items.extend([rapid(10.0, 0.0, 5.0), rapid(10.0, 0.0, 1.0)]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G4 P3\nG0 X10 Y0\nG0 Z1\n"), "{text}");
    assert_rapid_policy(text);
}

/// Regression (safety): the second file of a split job, whose first cut is where the first
/// tool stopped. Linking writes no XY rapid there, and the file wrote `G0 X10 Y20 Z1`.
#[test]
fn a_later_file_reaches_its_xy_at_clearance_too() {
    let mut items = head(1);
    items.extend([
        rapid(10.0, 20.0, 5.0),
        rapid(10.0, 20.0, 1.0),
        plunge(300.0, 10.0, 20.0, -3.0),
        rapid(10.0, 20.0, 5.0),
        Item::ToolChange {
            tool: "t2".into(),
            number: 2,
        },
        Item::Spindle {
            rpm: 20000.0,
            dir: SpindleDir::Cw,
        },
        rapid(10.0, 20.0, 1.0),
        plunge(300.0, 10.0, 20.0, -4.0),
        rapid(10.0, 20.0, 5.0),
    ]);
    let files = run(&program(items), &machine(), &grbl()).unwrap();
    assert_eq!(files.len(), 2);
    assert!(
        files[1]
            .text
            .contains("G54\nG0 Z5\nM3 S20000\nG0 X10 Y20\nG0 Z1\nG1 Z-4 F300\n"),
        "{}",
        files[1].text
    );
    for f in &files {
        assert_rapid_policy(&f.text);
    }
}

/// The post's own guard: a rapid that would change XY and Z on one line, or change XY below
/// the clearance height, is an error at its item and no file comes back.
#[test]
fn a_rapid_that_breaks_the_rapid_policy_is_an_error_never_output() {
    // XY and Z together.
    let mut items = head(1);
    items.extend([rapid(10.0, 10.0, 5.0), rapid(20.0, 20.0, 1.0)]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), ("invalid_ir", Some(4)), "{e}");
    assert!(e.message.contains("XY and along Z"), "{e}");
    // The same as a file's first move: the XY rapid comes first, the move itself is refused.
    let mut items = head(1);
    items.push(rapid(20.0, 20.0, 1.0));
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), ("invalid_ir", Some(3)), "{e}");
    // XY only, below the clearance height.
    let mut items = head(1);
    items.extend([
        rapid(10.0, 10.0, 5.0),
        rapid(10.0, 10.0, 1.0),
        rapid(20.0, 10.0, 1.0),
    ]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), ("invalid_ir", Some(5)), "{e}");
    assert!(e.message.contains("below the clearance height"), "{e}");
    // A file that would start below the clearance height cannot place its XY.
    let mut items = head(1);
    items.push(rapid(0.0, 0.0, 1.0));
    let names = BTreeMap::new();
    let (m, d, p) = (machine(), grbl(), program(items));
    let e = post(&PostInput {
        program: &p,
        start: at(0.0, 0.0, 4.0),
        safe_z: 5.0,
        machine: &m,
        workholding: &pathcraft_job::Workholding::Table,
        dialect: &d,
        wcs: WcsRegister::G54,
        job_name: "low",
        tool_names: &names,
        keep_down: false,
    })
    .unwrap_err();
    assert_eq!(e.code, "invalid_ir", "{e}");
    // Above the clearance height an XY rapid is fine.
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 8.0), rapid(10.0, 0.0, 8.0)]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G0 X0 Y0\nG0 Z8\nG0 X10\n"), "{text}");
}

/// Under the keep-down policy (a setup that uses `retract: minimum`, M2h.16, D121) an XY rapid
/// below the clearance height is written; a rapid in XY and along Z on one line is still an
/// error, and so is a file whose first XY move would be below the clearance height.
#[test]
fn keep_down_rapids_move_in_xy_below_the_clearance_height() {
    let names = BTreeMap::new();
    let post_kd = |items: Vec<Item>, start: Pose| {
        let (m, d, p) = (machine(), grbl(), program(items));
        post(&PostInput {
            program: &p,
            start,
            safe_z: 5.0,
            machine: &m,
            workholding: &pathcraft_job::Workholding::Table,
            dialect: &d,
            wcs: WcsRegister::G54,
            job_name: "low",
            tool_names: &names,
            keep_down: true,
        })
    };
    let mut items = head(1);
    items.extend([
        rapid(10.0, 10.0, 5.0),
        rapid(10.0, 10.0, 1.0),
        rapid(20.0, 10.0, 1.0),
        rapid(20.0, 30.0, 1.0),
    ]);
    let text = &post_kd(items, at(0.0, 0.0, 5.0)).unwrap()[0].text;
    assert!(text.contains("G0 Z1\nG0 X20\nG0 Y30\n"), "{text}");
    // Both at once: refused.
    let mut items = head(1);
    items.extend([rapid(10.0, 10.0, 5.0), rapid(20.0, 20.0, 1.0)]);
    let e = post_kd(items, at(0.0, 0.0, 5.0)).unwrap_err();
    assert!(e.message.contains("XY and along Z"), "{e}");
    // X and Y at once below the clearance height: refused (docs/gcode.md §1).
    let mut items = head(1);
    items.extend([
        rapid(10.0, 10.0, 5.0),
        rapid(10.0, 10.0, 1.0),
        rapid(20.0, 30.0, 1.0),
    ]);
    let e = post_kd(items, at(0.0, 0.0, 5.0)).unwrap_err();
    assert!(e.message.contains("X and Y at once"), "{e}");
    // At the clearance height a rapid may still move in X and Y at once.
    let mut items = head(1);
    items.extend([rapid(10.0, 10.0, 5.0), rapid(20.0, 30.0, 5.0)]);
    let text = &post_kd(items, at(0.0, 0.0, 5.0)).unwrap()[0].text;
    assert!(text.contains("G0 X20 Y30\n"), "{text}");
    // A file starting below the clearance height cannot place its XY there.
    let mut items = head(1);
    items.push(rapid(0.0, 0.0, 1.0));
    let e = post_kd(items, at(0.0, 0.0, 4.0)).unwrap_err();
    assert!(e.message.contains("below the clearance height"), "{e}");
}

/// GRBL acts on its real-time characters `!` (feed hold), `~` (cycle start) and `?` (status)
/// wherever they are in the stream, also inside a comment: no dialect writes them.
#[test]
fn comments_carry_no_real_time_characters() {
    for comments in [Comments::Paren, Comments::Semicolon] {
        let mut d = grbl();
        d.comments = comments;
        let mut items = head(1);
        items.push(Item::Comment("stop! ~go? (a;b)".into()));
        let names = BTreeMap::from([(1, "6 mm? flat!".to_owned())]);
        let (m, p) = (machine(), program(items));
        let files = post(&PostInput {
            program: &p,
            start: at(0.0, 0.0, 5.0),
            safe_z: 5.0,
            machine: &m,
            workholding: &pathcraft_job::Workholding::Table,
            dialect: &d,
            wcs: WcsRegister::G54,
            job_name: "hold! ~ what?",
            tool_names: &names,
            keep_down: false,
        })
        .unwrap();
        let text = &files[0].text;
        assert!(!text.contains(['!', '~', '?']), "{text}");
        assert!(text.contains("stop_ _go_ _a_b_"), "{text}");
        assert!(text.contains("PathCraft job: hold_ _ what_"), "{text}");
        assert!(text.contains("Tool T1: 6 mm_ flat_"), "{text}");
    }
}

/// A feed above 0 that rounds to `F0` at the dialect's decimals is an error at its operation,
/// not a line the controller stops on (or does not move for).
#[test]
fn a_feed_that_would_be_written_f0_is_an_error() {
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 5.0), feed(0.04, 10.0, 0.0, 5.0)]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!(
        (e.code, e.op_id.as_deref(), e.item),
        ("unsupported", Some("op-1"), Some(4)),
        "{e}"
    );
    assert!(e.message.contains("F0"), "{e}");
    assert!(e.to_string().contains("in operation op-1"), "{e}");
    // The smallest feed that is written is fine.
    let mut items = head(1);
    items.extend([rapid(0.0, 0.0, 5.0), feed(0.06, 10.0, 0.0, 5.0)]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G1 X10 F0.1\n"), "{text}");
}

/// An arc piece whose chord is a few output grid steps is written as a line: radius 4000 mm
/// with a chord of 0.001 mm was `G2 X10.001 Y0 I.. J-4000..`, a centre nine orders of magnitude
/// from a move of one count.
#[test]
fn an_arc_with_a_chord_of_a_few_grid_steps_is_a_line() {
    for chord in [0.001, 0.003] {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, 5.0),
            rapid(10.0, 0.0, 1.0),
            plunge(300.0, 10.0, 0.0, -1.0),
            arc_to(
                800.0,
                at(10.0 + chord, 0.0, -1.0),
                Vec3::new(10.0 + chord / 2.0, -4000.0, -1.0),
                UnitVec3::Z,
                false,
                0,
            ),
        ]);
        let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
        let m = motion(text);
        assert!(
            !m.iter().any(|l| l.starts_with("G2") || l.starts_with("G3")),
            "{text}"
        );
        let want = format!("G1 X{} F800", fmt_fixed(10.0 + chord, 3).unwrap());
        assert!(m.contains(&want.as_str()), "{want} not in\n{text}");
    }
    // A chord well above the bound is still an arc.
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, 5.0),
        rapid(10.0, 0.0, 1.0),
        plunge(300.0, 10.0, 0.0, -1.0),
        arc_to(
            800.0,
            at(12.0, 0.0, -1.0),
            Vec3::new(11.0, -40.0, -1.0),
            UnitVec3::Z,
            false,
            0,
        ),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(
        motion(text).iter().any(|l| l.starts_with("G2 X12 Y0 ")),
        "{text}"
    );
}

/// The plunge limit follows the line as written: an IR move that descends with an XY move
/// below half an output step is written as a pure `G1 Z..`, and is limited by `max_plunge`
/// (800), not by `max_cut` (4000) as its exact delta would have it.
#[test]
fn a_descent_that_is_written_as_pure_z_is_checked_against_max_plunge() {
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 5.0),
        rapid(0.0, 0.0, 1.0),
        feed(900.0, 0.0003, 0.0002, -1.0),
    ]);
    let e = run(&program(items), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), ("feed_limit", Some(5)), "{e}");
    assert!(e.message.contains("max_plunge"), "{e}");
    // At the plunge limit it is written, as the pure descent it is.
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 5.0),
        rapid(0.0, 0.0, 1.0),
        feed(800.0, 0.0003, 0.0002, -1.0),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G0 Z1\nG1 Z-1 F800\n"), "{text}");
    // A descent with an XY word, and a pure ascent, keep the cutting limit.
    let mut items = head(1);
    items.extend([
        rapid(0.0, 0.0, 5.0),
        rapid(0.0, 0.0, 1.0),
        feed(900.0, 0.001, 0.0, -1.0),
        feed(900.0, 0.001, 0.0, 0.0),
    ]);
    let text = &run(&program(items), &machine(), &grbl()).unwrap()[0].text;
    assert!(text.contains("G1 X0.001 Z-1 F900\nG1 Z0\n"), "{text}");
}

fn laser(mode: pathcraft_ir::LaserMode) -> Item {
    Item::Laser {
        tool: "diode".into(),
        mode,
    }
}

fn beam(power: f64, x: f64, y: f64) -> Item {
    mv(MoveKind::Beam { f: 1500.0, power }, at(x, y, 0.0))
}

/// The test machine with a laser of `s_full` and a power range.
fn laser_machine(s_full: f64, power_min: f64, power_max: f64) -> Machine {
    let mut m = machine();
    m.laser = Some(pathcraft_job::MachineLaser {
        s_full,
        power_min,
        power_max,
    });
    m
}

/// A laser program: armed, down to focus, two burning moves and a rapid straight after them,
/// a third burning move with overscan at the beam off before the rapid, disarmed.
fn laser_program() -> Program {
    use pathcraft_ir::LaserMode;
    program(vec![
        laser(LaserMode::Dynamic),
        rapid(10.0, 0.0, 5.0),
        rapid(10.0, 0.0, 0.0),
        beam(0.6, 20.0, 0.0),
        beam(0.6, 20.0, 5.0),
        rapid(20.0, 5.0, 5.0),
        rapid(30.0, 5.0, 5.0),
        rapid(30.0, 5.0, 0.0),
        beam(0.25, 35.0, 5.0),
        beam(0.0, 37.0, 5.0),
        rapid(37.0, 5.0, 5.0),
        laser(LaserMode::Off),
    ])
}

/// A dialect without a laser mode refuses laser work, at the item, and writes nothing: neither
/// the laser item nor a move's beam power is dropped to post the rest (AGENTS.md rule 2).
#[test]
fn laser_work_is_unsupported_by_a_dialect_without_laser_mode_never_posted_without_its_power() {
    use pathcraft_ir::LaserMode;
    let d = dialects::linuxcnc();
    assert!(d.laser.is_none());
    for m in [machine(), laser_machine(1000.0, 0.0, 1.0)] {
        let e = run(&laser_program(), &m, &d).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{e}");
        assert_eq!(
            (e.op_id.as_deref(), e.block, e.item),
            (Some("op-1"), Some(0), Some(0))
        );
        assert!(
            e.message.contains("linuxcnc") && e.message.contains("laser"),
            "{e}"
        );
        // A laser after spindle work in one program: refused at the laser item.
        let mut items = head(1);
        items.extend([rapid(10.0, 0.0, 5.0), feed(600.0, 20.0, 0.0, 5.0)]);
        items.push(Item::Spindle {
            rpm: 0.0,
            dir: SpindleDir::Off,
        });
        let first_laser = items.len();
        items.extend([
            laser(LaserMode::Dynamic),
            beam(1.0, 30.0, 0.0),
            laser(LaserMode::Off),
        ]);
        let e = run(&program(items), &m, &d).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{e}");
        assert_eq!(e.item, Some(first_laser));
    }
}

/// GRBL in laser mode, byte for byte: the header names `$32=1` and `$30`, M4 arms with the beam
/// dark, S is power × s_full on the burning lines, S0 before the rapid, M5 at the end, no
/// spindle start, coolant or tool-change words.
#[test]
fn grbl_writes_a_laser_program_in_laser_mode() {
    let files = run(&laser_program(), &laser_machine(1000.0, 0.0, 1.0), &grbl()).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        (files[0].tool, files[0].laser.as_deref()),
        (0, Some("diode"))
    );
    assert_eq!(
        files[0].text,
        "(PathCraft job: block)\n\
         (Laser: diode)\n\
         (Laser mode: set $32=1 and $30=1000 before running)\n\
         (Fit the laser, then set Z zero at its focus before running)\n\
         G21\n\
         G17 G90 G91.1 G94\n\
         G40 G80 G49\n\
         G54\n\
         G0 Z5\n\
         M4 S0\n\
         G0 X10 Y0\n\
         G0 Z0\n\
         G1 X20 F1500 S600\n\
         G1 Y5\n\
         S0\n\
         G0 Z5\n\
         G0 X30\n\
         G0 Z0\n\
         G1 X35 S250\n\
         G1 X37 S0\n\
         G0 Z5\n\
         M5\n\
         M5\n\
         G0 Z5\n\
         M30\n"
    );
}

/// A laser file's rapids cross below the clearance height, in X and Y at once (D161): linking
/// keeps the head clear under them and the oracle judges it. Its first XY move is still written
/// at the clearance height, and a rapid that moves in XY and along Z on one line is refused.
#[test]
fn a_laser_rapid_crosses_below_the_clearance_height() {
    use pathcraft_ir::LaserMode;
    let low = |last: Item| {
        program(vec![
            laser(LaserMode::Dynamic),
            rapid(10.0, 0.0, 5.0),
            rapid(10.0, 0.0, 0.0),
            beam(0.6, 20.0, 0.0),
            last,
            beam(0.5, 35.0, 5.0),
            laser(LaserMode::Off),
        ])
    };
    let m = laser_machine(1000.0, 0.0, 1.0);
    let files = run(&low(rapid(30.0, 5.0, 0.0)), &m, &grbl()).unwrap();
    let text = &files[0].text;
    assert!(
        text.contains("M4 S0\nG0 X10 Y0\nG0 Z0\nG1 X20 F1500 S600\nS0\nG0 X30 Y5\nG1 X35 S500\n"),
        "{text}"
    );
    let e = run(&low(rapid(30.0, 5.0, 1.0)), &m, &grbl()).unwrap_err();
    assert_eq!(e.code, code::INVALID_IR, "{e}");
    assert!(e.message.contains("XY and along Z"), "{e}");
}

/// Constant power (M3) is refused: it keeps the beam burning while the machine stands still, and
/// the oracle blocks it (W-LASERM3). Nothing is written.
#[test]
fn grbl_refuses_constant_laser_power() {
    use pathcraft_ir::LaserMode;
    let p = program(vec![
        laser(LaserMode::Constant),
        rapid(10.0, 0.0, 5.0),
        rapid(10.0, 0.0, 0.0),
        beam(0.5, 20.0, 0.0),
        laser(LaserMode::Off),
    ]);
    let e = run(&p, &laser_machine(1000.0, 0.0, 1.0), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), (code::UNSUPPORTED, Some(0)), "{e}");
    assert!(e.message.contains("M4") && e.message.contains("M3"), "{e}");
}

/// A machine without a laser cannot be told a power: `machine`, at the laser item.
#[test]
fn a_laser_program_needs_a_machine_with_a_laser() {
    let e = run(&laser_program(), &machine(), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), (code::MACHINE, Some(0)), "{e}");
    for s_full in [0.0, -1.0, 1000.5, f64::NAN] {
        let e = run(&laser_program(), &laser_machine(s_full, 0.0, 1.0), &grbl()).unwrap_err();
        assert_eq!((e.code, e.item), (code::MACHINE, Some(0)), "{s_full}: {e}");
    }
}

fn first_burn(text: &str) -> &str {
    text.lines()
        .find(|l| l.starts_with("G1") && l.contains(" S") && !l.ends_with(" S0"))
        .unwrap()
}

/// S is power × s_full; a burning power outside the machine's range is `power_limit` at its
/// move; rounding never leaves the range (the S on the grid next to the nearest, inside it), and
/// a burning power whose nearest S is S0 is an error, never a dark move.
#[test]
fn beam_power_is_written_within_the_machine_range_or_refused() {
    use pathcraft_ir::LaserMode;
    let one = |power: f64| {
        program(vec![
            laser(LaserMode::Dynamic),
            rapid(10.0, 0.0, 5.0),
            rapid(10.0, 0.0, 0.0),
            beam(power, 20.0, 0.0),
            laser(LaserMode::Off),
        ])
    };
    let post_one = |power: f64, m: &Machine| run(&one(power), m, &grbl());
    // Plain scaling.
    let m = laser_machine(12000.0, 0.0, 1.0);
    let text = &post_one(0.6, &m).unwrap()[0].text;
    assert_eq!(first_burn(text), "G1 X20 F1500 S7200");
    assert!(text.contains("(Laser mode: set $32=1 and $30=12000 before running)"));
    // Full power.
    let text = &post_one(1.0, &m).unwrap()[0].text;
    assert_eq!(first_burn(text), "G1 X20 F1500 S12000");
    // Outside the machine's range: refused at the move.
    let m = laser_machine(1000.0, 0.2, 0.8);
    for power in [0.1, 0.81] {
        let e = post_one(power, &m).unwrap_err();
        assert_eq!(
            (e.code, e.item),
            (code::POWER_LIMIT, Some(3)),
            "{power}: {e}"
        );
    }
    // Rounding to the nearest S would leave the range: 0.5 × 255 = 127.5 rounds to 128, which
    // is above 0.5; 127 is written. At the low end 0.1 × 255 = 25.5 rounds to 26 (inside).
    let m = laser_machine(255.0, 0.1, 0.5);
    assert_eq!(
        first_burn(&post_one(0.5, &m).unwrap()[0].text),
        "G1 X20 F1500 S127"
    );
    assert_eq!(
        first_burn(&post_one(0.1, &m).unwrap()[0].text),
        "G1 X20 F1500 S26"
    );
    let m = laser_machine(255.0, 0.102, 1.0);
    // 0.102 × 255 = 26.01 rounds to 26 (0.10196, below the range): 27 is written.
    assert_eq!(
        first_burn(&post_one(0.102, &m).unwrap()[0].text),
        "G1 X20 F1500 S27"
    );
    // A range narrower than one S step: no S fits.
    let m = laser_machine(10.0, 0.52, 0.58);
    let e = post_one(0.55, &m).unwrap_err();
    assert_eq!(e.code, code::POWER_LIMIT, "{e}");
    // A burning power that would be written as S0.
    let m = laser_machine(1000.0, 0.0, 1.0);
    let e = post_one(0.0004, &m).unwrap_err();
    assert_eq!((e.code, e.item), (code::UNSUPPORTED, Some(3)), "{e}");
    assert!(e.message.contains("S0"), "{e}");
    // 0 is always allowed: the beam off.
    let m = laser_machine(1000.0, 0.2, 0.8);
    let text = &post_one(0.0, &m).unwrap()[0].text;
    assert!(text.contains("G1 X20 F1500\n"), "{text}");
}

/// A laser file writes no coolant words: a coolant item there is refused, not dropped.
#[test]
fn a_laser_file_refuses_coolant() {
    use pathcraft_ir::LaserMode;
    let p = program(vec![
        laser(LaserMode::Dynamic),
        Item::Coolant {
            flood: false,
            mist: true,
        },
        laser(LaserMode::Off),
    ]);
    let e = run(&p, &laser_machine(1000.0, 0.0, 1.0), &grbl()).unwrap_err();
    assert_eq!((e.code, e.item), (code::UNSUPPORTED, Some(1)), "{e}");
}

/// Milling then laser work: the laser gets a file of its own (the controller switches to laser
/// mode between them), the milling file is unchanged, and the laser file has no spindle start,
/// coolant or tool-change words. The lines map to the laser file.
#[test]
fn milling_and_laser_work_go_to_separate_files() {
    use pathcraft_ir::LaserMode;
    let mut items = small().blocks.remove(0).items;
    let first_laser = items.len();
    items.extend(laser_program().blocks.remove(0).items);
    let p = program(items);
    let input_names = BTreeMap::from([(1, "6 mm flat (2F)".to_owned())]);
    let m = laser_machine(1000.0, 0.0, 1.0);
    let d = grbl();
    let posted = post_mapped(&PostInput {
        program: &p,
        start: at(0.0, 0.0, 5.0),
        safe_z: 5.0,
        machine: &m,
        workholding: &pathcraft_job::Workholding::Table,
        dialect: &d,
        wcs: WcsRegister::G54,
        job_name: "block",
        tool_names: &input_names,
        keep_down: false,
    })
    .unwrap();
    let files = &posted.files;
    assert_eq!(files.len(), 2);
    assert_eq!(
        files[0].text,
        run(&small(), &machine(), &grbl()).unwrap()[0].text
    );
    assert_eq!((files[0].tool, files[0].laser.as_deref()), (1, None));
    assert_eq!(
        (files[1].tool, files[1].laser.as_deref()),
        (0, Some("diode"))
    );
    let alone = run(&laser_program(), &m, &d).unwrap();
    assert_eq!(files[1].text, alone[0].text);
    for line in files[1].text.lines().filter(|l| !l.starts_with('(')) {
        for word in line.split(' ') {
            assert!(
                !["M3", "M7", "M8", "M9", "M6"].contains(&word) && !word.starts_with('T'),
                "{line}"
            );
        }
    }
    // The laser item's line (M4 S0) maps to file 1.
    let arm = posted.lines.iter().find(|l| l.item == first_laser).unwrap();
    assert_eq!(arm.file, 1);
    let line = files[1]
        .text
        .lines()
        .nth(arm.first + arm.count - 2)
        .unwrap();
    assert_eq!(line, "M4 S0");
    // Back to milling after the laser: a new milling file.
    let mut items = laser_program().blocks.remove(0).items;
    items.extend(small().blocks.remove(0).items);
    let files = run(&program(items), &m, &d).unwrap();
    assert_eq!(
        files.iter().map(|f| f.laser.is_some()).collect::<Vec<_>>(),
        [true, false]
    );
    let _ = LaserMode::Off;
}

/// A burning arc is written as G2/G3 with its S word; every rapid after burning is preceded by S0.
#[test]
fn a_burning_arc_carries_its_power() {
    use pathcraft_ir::LaserMode;
    let p = program(vec![
        laser(LaserMode::Dynamic),
        rapid(10.0, 0.0, 5.0),
        rapid(10.0, 0.0, 0.0),
        Item::Move(Move {
            kind: MoveKind::Beam {
                f: 1200.0,
                power: 0.5,
            },
            shape: Shape::Arc {
                center: Vec3::new(0.0, 0.0, 0.0),
                normal: UnitVec3::Z,
                ccw: true,
                turns: 0,
            },
            to: at(0.0, 10.0, 0.0),
            hint: vec![],
        }),
        rapid(0.0, 10.0, 5.0),
        laser(LaserMode::Off),
    ]);
    let text = &run(&p, &laser_machine(1000.0, 0.0, 1.0), &grbl()).unwrap()[0].text;
    assert!(
        text.contains("G0 Z0\nG3 X0 Y10 I-10 J0 F1200 S500\nS0\nG0 Z5\n"),
        "{text}"
    );
}

// Rotary output (M6.13, architecture §12.1).

const LINUXCNC: &str = include_str!("../../../machines/generic-linuxcnc-400x300.json");

/// The library's LinuxCNC router with an A axis along X added, turning about -X (RS274's
/// positive turn, gcode.md §2 item 15), its pivot on the G54 hint's Y and Z (D63).
fn rotary_machine(range: pathcraft_job::RotaryRange) -> Machine {
    let mut m = Machine::from_json(LINUXCNC).unwrap();
    m.axes.push(pathcraft_job::Axis::Rotary {
        name: "A".into(),
        dir: [-1.0, 0.0, 0.0],
        pivot: [0.0, 150.0, -60.0],
        range,
        max_feed: 3600.0,
        max_accel: 600.0,
        removable: false,
        body: None,
    });
    m.kinematics.part_side = vec!["A".into()];
    m
}

fn continuous() -> pathcraft_job::RotaryRange {
    pathcraft_job::RotaryRange::Continuous(pathcraft_job::Continuous::Continuous)
}

fn on_a() -> pathcraft_job::Workholding {
    pathcraft_job::Workholding::Rotary {
        joint: "A".into(),
        pivot: None,
    }
}

const SAFE_R: f64 = 30.0;

fn run_rotary(
    items: Vec<Item>,
    m: &Machine,
    d: &Dialect,
    workholding: &pathcraft_job::Workholding,
) -> Result<Vec<PostedFile>, PostError> {
    let mut p = program(items);
    p.blocks[0].axis_mode = AxisMode::Indexed;
    post(&PostInput {
        program: &p,
        start: at(0.0, 0.0, SAFE_R),
        safe_z: SAFE_R,
        machine: m,
        workholding,
        dialect: d,
        wcs: WcsRegister::G54,
        job_name: "bar",
        tool_names: &BTreeMap::new(),
        keep_down: false,
    })
}

fn reorient_to(axis: UnitVec3, deg: f64, to: (f64, f64, f64)) -> Item {
    Item::Reorient {
        axis,
        hint: vec![pathcraft_ir::JointHint {
            joint: "A".into(),
            deg,
        }],
        to: Vec3::new(to.0, to.1, to.2),
    }
}

/// The top face, then a quarter turn to the front (-Y) at the clearance height.
fn top_then_front() -> Vec<Item> {
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 10.0),
        rapid(10.0, 0.0, SAFE_R),
        reorient_to(-UnitVec3::Y, 90.0, (10.0, -SAFE_R, 0.0)),
        mv(
            MoveKind::Rapid,
            Pose::new(Vec3::new(20.0, -SAFE_R, 0.0), -UnitVec3::Y),
        ),
    ]);
    items
}

#[test]
fn a_reorientation_is_a_rapid_of_the_rotary_word_alone_on_the_clearance_surface() {
    let m = rotary_machine(continuous());
    let files = run_rotary(top_then_front(), &m, &dialects::linuxcnc(), &on_a()).unwrap();
    let text = &files[0].text;
    let motion: Vec<&str> = text.lines().filter(|l| !l.starts_with('(')).collect();
    // After the preamble: the retract, the file's own rotation, then the cut.
    let from = motion.iter().position(|l| *l == "G54").unwrap();
    assert_eq!(
        &motion[from + 1..],
        [
            "G0 Z30",
            "G0 A0",
            "M3 S18000",
            "G4 P3",
            "G0 X10 Y0",
            "G1 Z10 F500",
            "G0 Z30",
            "G0 A90",
            "G0 X20",
            "M5",
            "M9",
            "M30"
        ]
    );
    assert!(text.contains("(Origin on the A axis: zero Y and Z on its centreline)"));
    assert!(text.contains("(Controller config: [AXIS_A] WRAPPED_ROTARY = 0)"));
}

#[test]
fn every_file_commands_the_rotary_joint_after_its_retract() {
    let m = rotary_machine(continuous());
    let mut items = top_then_front();
    items.extend(head(2));
    items.push(mv(
        MoveKind::Rapid,
        Pose::new(Vec3::new(30.0, -SAFE_R, 0.0), -UnitVec3::Y),
    ));
    let files = run_rotary(items, &m, &dialects::linuxcnc(), &on_a()).unwrap();
    assert_eq!(files.len(), 2);
    let second: Vec<&str> = files[1]
        .text
        .lines()
        .filter(|l| !l.starts_with('('))
        .collect();
    let from = second.iter().position(|l| *l == "G54").unwrap();
    // The joint may stand anywhere when a file starts: its angle comes before any motion.
    assert_eq!(&second[from + 1..from + 3], ["G0 Z30", "G0 A90"]);
}

#[test]
fn a_rotation_below_the_clearance_surface_is_refused() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 10.0),
        reorient_to(-UnitVec3::Y, 90.0, (10.0, -SAFE_R, 0.0)),
    ]);
    let e = run_rotary(items, &m, &dialects::linuxcnc(), &on_a()).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert!(e.message.contains("below the clearance height"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
}

#[test]
fn an_index_angle_off_the_controllers_grid_is_an_error_naming_the_nearest() {
    let m = rotary_machine(continuous());
    let (s, c) = pathcraft_geom::m::sin_cos_deg(90.0004);
    let axis = UnitVec3::new(Vec3::new(0.0, -s, c)).unwrap();
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        reorient_to(axis, 90.0004, (10.0, -SAFE_R, 0.0)),
    ]);
    let e = run_rotary(items, &m, &dialects::linuxcnc(), &on_a()).unwrap_err();
    assert_eq!(e.code, "unsupported");
    assert!(e.message.contains("90° and 90.001°"), "{e}");
}

#[test]
fn the_rotary_range_is_the_envelope() {
    let m = rotary_machine(pathcraft_job::RotaryRange::Limited {
        min: -10.0,
        max: 100.0,
    });
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        reorient_to(-UnitVec3::Z, 180.0, (10.0, 0.0, -SAFE_R)),
    ]);
    let e = run_rotary(items, &m, &dialects::linuxcnc(), &on_a()).unwrap_err();
    assert_eq!(e.code, "envelope");
}

#[test]
fn a_rotary_setup_needs_a_dialect_and_machine_that_write_it() {
    let m = rotary_machine(continuous());
    // GRBL has no verified rotary entry.
    let e = run_rotary(top_then_front(), &m, &grbl(), &on_a()).unwrap_err();
    assert_eq!(e.code, "unsupported");
    assert!(e.message.contains("no verified rotary output"), "{e}");
    // The workholding names a joint the machine lacks.
    let on_b = pathcraft_job::Workholding::Rotary {
        joint: "B".into(),
        pivot: None,
    };
    assert_eq!(
        run_rotary(top_then_front(), &m, &dialects::linuxcnc(), &on_b)
            .unwrap_err()
            .code,
        "unsupported_axis_mode"
    );
    // A table setup on the same machine does not turn the joint.
    let e = run_rotary(
        top_then_front(),
        &m,
        &dialects::linuxcnc(),
        &pathcraft_job::Workholding::Table,
    )
    .unwrap_err();
    assert_eq!(e.code, "unsupported_axis_mode");
    // Laser work in a rotary setup.
    let mut items = vec![Item::Laser {
        tool: "diode".into(),
        mode: pathcraft_ir::LaserMode::Dynamic,
    }];
    items.push(Item::Laser {
        tool: "diode".into(),
        mode: pathcraft_ir::LaserMode::Off,
    });
    assert_eq!(
        run_rotary(items, &m, &dialects::linuxcnc(), &on_a())
            .unwrap_err()
            .code,
        "unsupported"
    );
}

#[test]
fn a_table_setup_writes_no_rotary_word() {
    // The same machine, a 3-axis program: byte for byte what the post wrote before M6.13.
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([rapid(10.0, 0.0, 5.0), feed(500.0, 10.0, 0.0, 1.0)]);
    let mut p = program(items);
    p.blocks[0].axis_mode = AxisMode::Fixed;
    let text = &run(&p, &m, &dialects::linuxcnc()).unwrap()[0].text;
    assert!(
        !text.contains(" A") && !text.contains("WRAPPED_ROTARY"),
        "{text}"
    );
}

/// The IR gives the tip after a reorientation (`to`); a rotary-only move must leave it there
/// through the machine's kinematics, or the post refuses before writing the rotation: it never
/// moves X, Y or Z to make up the difference.
#[test]
fn a_reorientation_whose_tip_the_machine_does_not_reach_is_refused() {
    let m = rotary_machine(continuous());
    let with_to = |to: (f64, f64, f64)| {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, SAFE_R),
            reorient_to(-UnitVec3::Y, 90.0, to),
        ]);
        run_rotary(items, &m, &dialects::linuxcnc(), &on_a())
    };
    // Within the tolerance: written.
    let ok = with_to((10.0, -SAFE_R + 0.5e-6, 0.0)).unwrap();
    assert!(ok[0].text.contains("\nG0 A90\n"));
    // Off by more, or turned the other way (A = +90 about -X takes +Z to -Y, not +Y).
    for to in [(10.0, -SAFE_R + 2e-6, 0.0), (10.0, SAFE_R, 0.0)] {
        let e = with_to(to).unwrap_err();
        assert_eq!(e.code, "invalid_ir", "{to:?}");
        assert!(
            e.message.contains("the program and the machine disagree"),
            "{e}"
        );
        assert_eq!((e.block, e.item), (Some(0), Some(4)));
    }
}

/// #570's review, S1: a reorientation that keeps the angle writes nothing, and its `to` is
/// still checked: a different tip at the same angle is refused, not posted silently.
#[test]
fn a_reorientation_that_keeps_the_angle_still_checks_its_tip() {
    let m = rotary_machine(continuous());
    let twice = |second: (f64, f64, f64)| {
        let mut items = head(1);
        items.extend([
            rapid(10.0, 0.0, SAFE_R),
            reorient_to(-UnitVec3::Y, 90.0, (10.0, -SAFE_R, 0.0)),
            reorient_to(-UnitVec3::Y, 90.0, second),
        ]);
        run_rotary(items, &m, &dialects::linuxcnc(), &on_a())
    };
    let files = twice((10.0, -SAFE_R, 0.0)).unwrap();
    assert_eq!(files[0].text.matches("G0 A90").count(), 1);
    let e = twice((55.0, -SAFE_R, 7.0)).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert!(
        e.message.contains("the program and the machine disagree"),
        "{e}"
    );
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
}

/// #570's review, S2: the angle is solved at the tip after the turn, not at the old tip in the
/// new frame, so a Z travel that stops short of the old tip's mirror image refuses nothing.
#[test]
fn a_reorientation_is_solved_at_its_own_tip() {
    let mut m = rotary_machine(continuous());
    // Z from -120 to 0 at the hint's Z of -100: -20 to 100 in WCS terms.
    m.wcs_hint.insert(WcsRegister::G54, [200.0, 150.0, -100.0]);
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        reorient_to(-UnitVec3::Z, 180.0, (10.0, 0.0, -SAFE_R)),
    ]);
    let files = run_rotary(items, &m, &dialects::linuxcnc(), &on_a()).unwrap();
    assert!(files[0].text.contains("\nG0 A180\n"), "{}", files[0].text);
}

/// #570's review, S3: the clearance cylinder's argument needs the joint across the tool axis,
/// and RS274 gives each letter its axis.
#[test]
fn a_rotary_joint_along_the_tool_axis_or_off_its_letter_is_refused() {
    let with = |name: &str, dir: [f64; 3]| {
        let mut m = Machine::from_json(LINUXCNC).unwrap();
        m.axes.push(pathcraft_job::Axis::Rotary {
            name: name.into(),
            dir,
            pivot: [200.0, 150.0, -60.0],
            range: continuous(),
            max_feed: 3600.0,
            max_accel: 600.0,
            removable: false,
            body: None,
        });
        m.kinematics.part_side = vec![name.into()];
        let on = pathcraft_job::Workholding::Rotary {
            joint: name.into(),
            pivot: None,
        };
        let mut items = head(1);
        items.push(rapid(10.0, 0.0, SAFE_R));
        run_rotary(items, &m, &dialects::linuxcnc(), &on)
    };
    for (name, dir) in [
        ("C", [0.0, 0.0, -1.0]),
        ("A", [0.0, 1.0, 0.0]),
        ("B", [1.0, 0.0, 0.0]),
    ] {
        let e = with(name, dir).unwrap_err();
        assert_eq!(e.code, "unsupported_axis_mode", "{name}: {e}");
    }
    // A about either sign of X, and B about Y, are written.
    assert!(with("A", [1.0, 0.0, 0.0]).is_ok());
    assert!(with("B", [0.0, -1.0, 0.0]).is_ok());
}

/// D112: a machine moved onto a controller that cuts arcs as segments gets that controller's
/// default tolerance: FluidNC's `arc_tolerance_mm` default and GRBL's `$12` (0.002 mm); LinuxCNC
/// cuts arcs exactly, and an unknown id has none.
#[test]
fn the_default_arc_tolerance_of_each_controller() {
    let fluidnc = dialects::fluidnc().arc_segments.unwrap().default_mm;
    assert_eq!(dialects::default_arc_tolerance_mm("fluidnc"), Some(fluidnc));
    assert_eq!(dialects::default_arc_tolerance_mm("grbl-1.1"), Some(0.002));
    assert_eq!(dialects::default_arc_tolerance_mm("linuxcnc"), None);
    assert_eq!(dialects::default_arc_tolerance_mm("no-such"), None);
}

// Simultaneous output (M7.10, architecture §12.1).

/// `items` as one Simultaneous block of a setup on the A axis.
fn run_simultaneous(items: Vec<Item>, m: &Machine) -> Result<Vec<PostedFile>, PostError> {
    run_blocks(vec![(AxisMode::Simultaneous, items)], m)
}

fn run_blocks(
    blocks: Vec<(AxisMode, Vec<Item>)>,
    m: &Machine,
) -> Result<Vec<PostedFile>, PostError> {
    run_blocks_on(blocks, m, &dialects::linuxcnc())
}

fn run_blocks_on(
    blocks: Vec<(AxisMode, Vec<Item>)>,
    m: &Machine,
    d: &Dialect,
) -> Result<Vec<PostedFile>, PostError> {
    let p = Program {
        setup: "bar".into(),
        blocks: blocks
            .into_iter()
            .enumerate()
            .map(|(i, (axis_mode, items))| Block {
                source: OpRef {
                    op_id: format!("op-{}", i + 1),
                    region: None,
                },
                axis_mode,
                items,
            })
            .collect(),
    };
    post(&PostInput {
        program: &p,
        start: at(0.0, 0.0, SAFE_R),
        safe_z: SAFE_R,
        machine: m,
        workholding: &on_a(),
        dialect: d,
        wcs: WcsRegister::G54,
        job_name: "bar",
        tool_names: &BTreeMap::new(),
        keep_down: false,
    })
}

/// The tool axis at A = `deg` (the joint turns about -X, so +Z goes to -Y at 90°).
fn axis_at(deg: f64) -> UnitVec3 {
    let (s, c) = pathcraft_geom::m::sin_cos_deg(deg);
    UnitVec3::new(Vec3::new(0.0, -s, c)).unwrap()
}

/// The tip at `r` from the A axis along the tool axis of A = `deg`, at `x`.
fn on_axis_at(x: f64, r: f64, deg: f64) -> Pose {
    let a = axis_at(deg);
    Pose::new(Vec3::new(x, 0.0, 0.0) + a.get() * r, a)
}

/// A turn with the tip about the A axis (an arc about +X through the WCS origin) to the pose
/// `to`, by `turns` whole turns more, with `hint` (degrees) at its end.
fn about_a(kind: MoveKind, to: Pose, turns: u32, hint: Option<f64>) -> Item {
    Item::Move(Move {
        kind,
        shape: Shape::Arc {
            center: Vec3::new(to.p.x, 0.0, 0.0),
            normal: UnitVec3::X,
            ccw: true,
            turns,
        },
        to,
        hint: hint
            .map(|deg| pathcraft_ir::JointHint {
                joint: "A".into(),
                deg,
            })
            .into_iter()
            .collect(),
    })
}

fn after_wcs(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('(')).collect();
    let from = lines.iter().position(|l| *l == "G54").unwrap();
    lines[from + 1..].to_vec()
}

#[test]
fn a_rapid_about_the_rotary_axis_is_one_line_with_its_unwrapped_word() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        // A quarter turn with a travel along the axis: one line, the joint's own motion.
        about_a(MoveKind::Rapid, on_axis_at(20.0, SAFE_R, 90.0), 0, None),
        // A turn and a quarter more, by hint: the word is the unwrapped angle.
        about_a(
            MoveKind::Rapid,
            on_axis_at(20.0, SAFE_R, 180.0),
            1,
            Some(540.0),
        ),
    ]);
    let files = run_simultaneous(items, &m).unwrap();
    assert_eq!(
        after_wcs(&files[0].text),
        [
            "G0 Z30",
            "G0 A0",
            "M3 S18000",
            "G4 P3",
            "G0 X10 Y0",
            "G0 X20 A90",
            "G0 A540",
            "M5",
            "M9",
            "M30"
        ]
    );
}

fn cut(f: f64) -> MoveKind {
    MoveKind::Feed {
        f,
        class: FeedClass::Cut,
    }
}

/// LinuxCNC with `G93` on: a test-only copy until M7.2 enables it on the real dialect.
fn linuxcnc_g93() -> Dialect {
    let mut d = dialects::linuxcnc();
    if let Some(r) = d.rotary.as_mut() {
        r.inverse_time = true;
    }
    d
}

fn run_g93(items: Vec<Item>, m: &Machine) -> Result<Vec<PostedFile>, PostError> {
    run_blocks_on(vec![(AxisMode::Simultaneous, items)], m, &linuxcnc_g93())
}

/// The F of each `G1` line with a rotary word, and its line.
fn inverse_lines(text: &str) -> Vec<(&str, f64)> {
    text.lines()
        .filter(|l| l.starts_with("G1") && l.contains(" A"))
        .map(|l| {
            let f = l
                .split_whitespace()
                .find_map(|w| w.strip_prefix('F'))
                .unwrap_or_else(|| panic!("no F on `{l}`"))
                .parse()
                .unwrap();
            (l, f)
        })
        .collect()
}

/// M7.11: a feed move that turns the joint is written in inverse time: `G93` before the run,
/// F on every line (the line takes 1/F minutes, its tip's path length over the IR's feed),
/// `G94` and F again before the next feed move without rotary motion, and no file ends in
/// `G93`.
#[test]
fn a_feed_move_that_turns_the_joint_is_written_in_inverse_time() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 24.0),
        // A quarter turn at radius 24 with 10 mm along the axis: a helix of length
        // √((24·π/2)² + 10²), one line.
        about_a(cut(500.0), on_axis_at(20.0, 24.0, 90.0), 0, None),
        // A cut that keeps the angle interrupts the run.
        mv(cut(500.0), on_axis_at(30.0, 24.0, 90.0)),
        about_a(cut(400.0), on_axis_at(30.0, 24.0, 180.0), 0, None),
        mv(MoveKind::Rapid, on_axis_at(30.0, SAFE_R, 180.0)),
    ]);
    let files = run_g93(items, &m).unwrap();
    let lines = after_wcs(&files[0].text);
    let arc = 24.0 * std::f64::consts::FRAC_PI_2;
    let helix = (arc * arc + 100.0).sqrt();
    let quarter = 24.0 * std::f64::consts::FRAC_PI_2;
    assert_eq!(
        lines,
        [
            "G0 Z30",
            "G0 A0",
            "M3 S18000",
            "G4 P3",
            "G0 X10 Y0",
            "G1 Z24 F500",
            "G93",
            &format!("G1 X20 A90 F{}", fmt_fixed(500.0 / helix, 3).unwrap()),
            "G94",
            "G1 X30 F500",
            "G93",
            &format!("G1 A180 F{}", fmt_fixed(400.0 / quarter, 3).unwrap()),
            "G0 Z30",
            "G94",
            "M5",
            "M9",
            "M30"
        ]
    );
}

/// M7.11: a dialect whose `G93` is not enabled refuses a feed move that turns the joint,
/// naming itself, where it is; one that keeps the angle is written as before. Every real
/// dialect until M7.2: LinuxCNC's `G93` is documented and waits for its simulator check.
#[test]
fn a_dialect_without_enabled_g93_refuses_a_turning_feed_move() {
    let m = rotary_machine(continuous());
    let d = dialects::linuxcnc();
    assert!(
        dialects::all()
            .iter()
            .all(|d| d.rotary.is_none_or(|r| !r.inverse_time))
    );
    for turning in [
        about_a(cut(500.0), on_axis_at(20.0, SAFE_R, 90.0), 0, None),
        mv(
            cut(500.0),
            Pose::new(Vec3::new(30.0, -10.0, 20.0), axis_at(20.0)),
        ),
    ] {
        let mut items = head(1);
        items.extend([rapid(10.0, 0.0, SAFE_R), turning]);
        let e = run_blocks_on(vec![(AxisMode::Simultaneous, items)], &m, &d).unwrap_err();
        assert_eq!(e.code, "unsupported", "{e}");
        assert!(
            e.message.contains("G93") && e.message.contains("dialect linuxcnc"),
            "{e}"
        );
        assert_eq!((e.block, e.item), (Some(0), Some(4)));
    }
    let mut items = head(1);
    items.extend([rapid(10.0, 0.0, SAFE_R), feed(500.0, 20.0, 0.0, SAFE_R)]);
    assert!(run_blocks_on(vec![(AxisMode::Simultaneous, items)], &m, &d).is_ok());
}

/// M7.11: a line whose rounded F is more than 0.5 % off is cut into halves in joint space until
/// every part's is within it; each part's F is its own length over the feed.
#[test]
fn an_inverse_time_f_is_within_half_a_percent_of_its_length_over_the_feed() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 24.0),
        // 1 mm/min over 39 mm: F 0.0256 rounds to 0.026, 1.6 % off; quartered, F 0.1026.
        about_a(cut(1.0), on_axis_at(20.0, 24.0, 90.0), 0, None),
    ]);
    let files = run_g93(items, &m).unwrap();
    let lines = inverse_lines(&files[0].text);
    assert_eq!(lines.len(), 4, "{lines:?}");
    let arc = 24.0 * std::f64::consts::FRAC_PI_2;
    let helix = (arc * arc + 100.0).sqrt();
    for (line, f) in &lines {
        let exact = 1.0 / (helix / 4.0);
        assert!((f - exact).abs() / exact <= 0.005, "{line}: {exact}");
    }
    assert_eq!(lines[3].0, "G1 X20 A90 F0.103");
}

/// M7.11: the joint rates of what is written stay within each joint's `max_feed`, and the
/// linear axes' speed within `max_cut`: past either the line is `feed_limit`, never lowered.
#[test]
fn an_inverse_time_line_past_a_joints_max_feed_is_refused() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 5.0),
        // A quarter turn at radius 5 at 3000 mm/min: 90° in 0.0026 min, 34 000°/min.
        about_a(cut(3000.0), on_axis_at(10.0, 5.0, 90.0), 0, None),
    ]);
    let e = run_g93(items, &m).unwrap_err();
    assert_eq!(e.code, "feed_limit", "{e}");
    assert!(
        e.message.contains("joint A") && e.message.contains("3600"),
        "{e}"
    );
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
}

/// M7.16: a feed lowered exactly to a joint's `max_feed` (as linking lowers it) is written at
/// the grid value at or below the F that meets the limit, where the nearest one would pass it:
/// 70° at 3600°/min is F 51.428571…, whose nearest value 51.429 turns A at 3600.03°/min. The
/// written 51.428 is within the 0.5 % of the exact F that every inverse-time F is held to.
#[test]
fn an_inverse_time_f_at_a_joints_max_feed_is_rounded_to_stay_within_it() {
    let m = rotary_machine(continuous());
    let turn = 70.0_f64;
    // The tip's path at radius 5, and the feed that turns A at exactly 3600°/min along it.
    let length = 5.0 * turn.to_radians();
    let f = length * 3600.0 / turn;
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        feed(500.0, 10.0, 0.0, 5.0),
        about_a(cut(f), on_axis_at(10.0, 5.0, turn), 0, None),
    ]);
    let files = run_g93(items.clone(), &m).unwrap();
    let lines = inverse_lines(&files[0].text);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, "G1 A70 F51.428");
    assert!(turn * lines[0].1 <= 3600.0, "{lines:?}");
    // A feed 0.6 % above the limit is beyond what rounding F may take off: still refused.
    let n = items.len() - 1;
    items[n] = about_a(cut(f * 1.006), on_axis_at(10.0, 5.0, turn), 0, None);
    let e = run_g93(items, &m).unwrap_err();
    assert_eq!(e.code, "feed_limit", "{e}");
}

#[test]
fn a_rapid_turns_the_joint_only_on_the_clearance_surface() {
    let m = rotary_machine(continuous());
    // Below the clearance height.
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        rapid(10.0, 0.0, 20.0),
        about_a(MoveKind::Rapid, on_axis_at(10.0, 20.0, 90.0), 0, None),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert!(e.message.contains("turn the rotary axis A"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(5)));
    // A straight rapid that turns the joint: its parts move Z with it.
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        mv(
            MoveKind::Rapid,
            Pose::new(Vec3::new(10.0, -SAFE_R, SAFE_R), axis_at(45.0)),
        ),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert!(e.message.contains("move along Z"), "{e}");
}

#[test]
fn the_rotary_range_and_the_envelope_hold_along_a_move() {
    // The rotary range at a turn's end: the chain's check of the IR finds it first, as a pose
    // the machine cannot reach.
    let m = rotary_machine(pathcraft_job::RotaryRange::Limited {
        min: -10.0,
        max: 100.0,
    });
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        about_a(MoveKind::Rapid, on_axis_at(10.0, SAFE_R, 180.0), 0, None),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "invalid_ir", "{e}");
    assert!(e.message.contains("joint A would move to"), "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(4)));
    // A turn to the range's end, rounded past it as written: the word is checked as well.
    let m = rotary_machine(pathcraft_job::RotaryRange::Limited {
        min: -10.0,
        max: 99.9996,
    });
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        about_a(MoveKind::Rapid, on_axis_at(10.0, SAFE_R, 99.9996), 0, None),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "envelope", "{e}");
    assert!(e.message.contains("written as 100°"), "{e}");
    // A line whose ends lie inside Z's travel while its middle does not: from A = 45 to
    // A = -45 at 20 mm from the axis, the tip straight, Z (along the tool axis) dips to 14.1 mm
    // halfway. Z's travel ends 15 mm above the axis.
    let mut m = rotary_machine(continuous());
    m.wcs_hint.insert(WcsRegister::G54, [200.0, 150.0, -135.0]);
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        about_a(MoveKind::Rapid, on_axis_at(10.0, SAFE_R, 45.0), 0, None),
        mv(
            MoveKind::Feed {
                f: 300.0,
                class: FeedClass::Plunge,
            },
            on_axis_at(10.0, 20.0, 45.0),
        ),
        mv(
            MoveKind::Feed {
                f: 500.0,
                class: FeedClass::Cut,
            },
            Pose::new(
                Vec3::new(10.0, 20.0 * 0.5_f64.sqrt(), 20.0 * 0.5_f64.sqrt()),
                axis_at(-45.0),
            ),
        ),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "envelope", "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(6)));
}

/// A turn may end off the grid of rotary words: it is written rounded, within its budget. A
/// later Indexed block at that angle is refused; it needs an exact angle.
#[test]
fn an_angle_off_the_grid_is_rounded_in_a_simultaneous_block_only() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        about_a(MoveKind::Rapid, on_axis_at(20.0, SAFE_R, 45.0004), 0, None),
        mv(MoveKind::Rapid, on_axis_at(30.0, SAFE_R, 45.0004)),
    ]);
    let files = run_simultaneous(items.clone(), &m).unwrap();
    let lines = after_wcs(&files[0].text);
    assert!(lines.contains(&"G0 X20 A45"), "{lines:?}");
    assert!(lines.contains(&"G0 X30"), "{lines:?}");
    let next = vec![mv(MoveKind::Rapid, on_axis_at(40.0, SAFE_R, 45.0004))];
    let e = run_blocks(
        vec![(AxisMode::Simultaneous, items), (AxisMode::Indexed, next)],
        &m,
    )
    .unwrap_err();
    assert_eq!(e.code, "unsupported");
    assert!(
        e.message.contains("a reorientation sets an exact angle"),
        "{e}"
    );
    assert_eq!((e.block, e.item), (Some(1), Some(0)));
}

/// A turn whose arc does not turn about the joint's direction is not one the machine makes:
/// `ir::validate_on_chain` refuses it (architecture §4, invariant 2).
#[test]
fn a_turn_the_machine_cannot_make_is_invalid_ir() {
    let m = rotary_machine(continuous());
    let mut items = head(1);
    items.extend([
        rapid(10.0, 0.0, SAFE_R),
        Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Arc {
                center: Vec3::new(10.0, 0.0, 0.0),
                normal: UnitVec3::Y,
                ccw: true,
                turns: 0,
            },
            to: Pose::new(Vec3::new(10.0 + SAFE_R, 0.0, 0.0), UnitVec3::X),
            hint: vec![],
        }),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "invalid_ir", "{e}");
    assert_eq!((e.block, e.item), (Some(0), Some(4)));
}

/// The joint standing still, a tool passes through the joint's axis, ends on it, runs along it
/// and cuts beyond it (M7.24, architecture §12.1 "No singularity at the joint's axis"): the
/// heights along the tool axis are the Z words, negative beyond the axis, in an Indexed block
/// and in a Simultaneous one, at A = 0 and at an angle, with and without inverse time.
#[test]
fn a_move_through_the_joints_axis_with_the_joint_still_is_written_as_any_other() {
    let m = rotary_machine(continuous());
    let cuts = |deg: f64| {
        [
            mv(MoveKind::Rapid, on_axis_at(10.0, SAFE_R, deg)),
            mv(cut(300.0), on_axis_at(10.0, 8.0, deg)),
            // Through the axis, back onto it, along it, and on beyond it.
            mv(cut(300.0), on_axis_at(10.0, -8.0, deg)),
            mv(cut(300.0), on_axis_at(10.0, 0.0, deg)),
            mv(cut(300.0), on_axis_at(20.0, 0.0, deg)),
            mv(cut(300.0), on_axis_at(20.0, -5.0, deg)),
            mv(MoveKind::Rapid, on_axis_at(20.0, SAFE_R, deg)),
        ]
    };
    let motion = [
        "G1 Z8 F300",
        "G1 Z-8",
        "G1 Z0",
        "G1 X20",
        "G1 Z-5",
        "G0 Z30",
        "M5",
        "M9",
        "M30",
    ];
    let tail = |files: &[PostedFile]| {
        let lines = after_wcs(&files[0].text);
        let from = lines.iter().position(|l| *l == "G1 Z8 F300").unwrap();
        lines[from..]
            .iter()
            .map(|l| (*l).to_owned())
            .collect::<Vec<_>>()
    };
    for deg in [0.0, 30.0] {
        // Indexed: the part is turned by a reorientation before the spindle starts.
        let mut items = head(1);
        if deg != 0.0 {
            items.insert(
                1,
                Item::Reorient {
                    axis: axis_at(deg),
                    hint: vec![],
                    to: on_axis_at(0.0, SAFE_R, deg).p,
                },
            );
        }
        items.extend(cuts(deg));
        let files = run_blocks(vec![(AxisMode::Indexed, items)], &m).unwrap();
        assert_eq!(tail(&files), motion, "indexed at {deg}");
        // Simultaneous: a turn on the clearance cylinder, then the same lines, their joint
        // standing still.
        let mut items = head(1);
        if deg != 0.0 {
            items.push(about_a(
                MoveKind::Rapid,
                on_axis_at(0.0, SAFE_R, deg),
                0,
                None,
            ));
        }
        items.extend(cuts(deg));
        for d in [dialects::linuxcnc(), linuxcnc_g93()] {
            let files =
                run_blocks_on(vec![(AxisMode::Simultaneous, items.clone())], &m, &d).unwrap();
            assert_eq!(tail(&files), motion, "simultaneous at {deg}");
            assert!(!files[0].text.contains("G93"), "{}", files[0].text);
        }
    }
    // A line that turns the tool with its tip on the joint's axis stays invalid IR (D143).
    let mut items = head(1);
    items.extend([
        mv(MoveKind::Rapid, on_axis_at(10.0, SAFE_R, 0.0)),
        mv(cut(300.0), on_axis_at(10.0, 0.0, 30.0)),
    ]);
    let e = run_simultaneous(items, &m).unwrap_err();
    assert_eq!(e.code, "invalid_ir");
    assert_eq!((e.block, e.item), (Some(0), Some(4)));
    assert!(
        e.message.contains("lies on the rotary joint's axis"),
        "{}",
        e.message
    );
}

mod off_axis;
