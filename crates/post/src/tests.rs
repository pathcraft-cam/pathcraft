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
        dialect: d,
        wcs: WcsRegister::G54,
        job_name: "block",
        tool_names: &names,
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
M5
M9
G0 Z5
M30
";
    assert_eq!(files[0].text, want);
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
    let arc = Item::Move(Move {
        kind: MoveKind::Feed {
            f: 500.0,
            class: FeedClass::Cut,
        },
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
    for f in &files {
        assert!(
            f.text.contains("G21\n") && f.text.ends_with("G0 Z5\nM30\n"),
            "{}",
            f.text
        );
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
        select: Default::default(),
        wants_leads: false,
        helix_r: None,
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
        setup_pointer: ctx.setup_pointer.clone(),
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
