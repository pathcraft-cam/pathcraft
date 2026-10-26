use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Job;
use pathcraft_job::Machine;
use pathcraft_strategy::Chain;
use pathcraft_strategy::Context;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

fn job_json(extra_op: serde_json::Value) -> String {
    let mut op = serde_json::json!({
        "id": "op-1",
        "tool": "flat6",
        "kind": { "facing": {} },
        "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
    });
    if let (Some(o), Some(e)) = (op.as_object_mut(), extra_op.as_object()) {
        o.extend(e.clone());
    }
    serde_json::json!({
        "schema": "pathcraft.job/1",
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{ "id": "block", "source": { "path": "part.stl", "sha256": "0".repeat(64), "format": "stl" } }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [op]
        }]
    })
    .to_string()
}

/// Facing from the job file to a validated IR program; the part's top is 1 mm below the stock.
fn program(extra_op: serde_json::Value) -> (Program, Context, Vec<Chain>) {
    let m = Machine::from_json(MACHINE).unwrap();
    let job = Job::from_json(&job_json(extra_op), &BTreeMap::from([(m.id.clone(), m)])).unwrap();
    let part = Aabb3 {
        min: Vec3::new(0.0, 0.0, 0.0),
        max: Vec3::new(100.0, 60.0, 20.0),
    };
    let ctx = Context::from_job(&job, 0, 0, &|id| (id == "block").then_some(part)).unwrap();
    let op = &job.setups[0].operations[0];
    let plan = pathcraft_strategy::plan(&op.kind, &ctx).unwrap();
    let params = LinkParams {
        op_pointer: ctx.op_pointer.clone(),
        setup_pointer: ctx.setup_pointer.clone(),
        safe_z: ctx.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
    };
    let start = Pose::new(Vec3::new(0.0, 0.0, ctx.safe_z), UnitVec3::Z);
    let linked = link(&plan.toolpath, &params, start).unwrap();
    let mut items = vec![
        Item::ToolChange {
            tool: "flat6".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
    ];
    items.extend(linked.items);
    let program = Program {
        setup: "top".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "op-1".into(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items,
        }],
    };
    assert_eq!(pathcraft_ir::validate(&program, start), Ok(()));
    (program, ctx, plan.toolpath.chains)
}

fn moves(p: &Program) -> Vec<&Move> {
    p.blocks
        .iter()
        .flat_map(|b| &b.items)
        .filter_map(|i| match i {
            Item::Move(m) => Some(m),
            _ => None,
        })
        .collect()
}

/// The strict rapid policy (architecture §3): each rapid moves along the axis only, or across it
/// at safe_z only; descents stop at least 1 mm above `floor`.
fn assert_rapid_policy(p: &Program, start: Vec3, safe_z: f64, floor: f64) {
    let mut at = start;
    for m in moves(p) {
        let to = m.to.p;
        if m.kind == MoveKind::Rapid {
            let along = to.x == at.x && to.y == at.y;
            let across = to.z == at.z && to.z == safe_z;
            assert!(along ^ across, "rapid {at} -> {to} breaks the rapid policy");
            if to.z < at.z {
                assert!(
                    to.z >= floor + RAPID_STANDOFF,
                    "rapid descent to {} below the standoff",
                    to.z
                );
            }
        }
        at = to;
    }
}

#[test]
fn facing_end_to_end_is_valid_ir_and_obeys_the_rapid_policy() {
    let (p, ctx, chains) = program(serde_json::json!({}));
    assert_eq!(ctx.safe_z, 5.0);
    assert_eq!(ctx.part_top, Some(-1.0));
    assert_eq!(chains.len(), 1);
    assert_rapid_policy(&p, Vec3::new(0.0, 0.0, 5.0), 5.0, 0.0);
    let m = moves(&p);
    // XY to the first pass start at safe_z, rapid down to 1 mm above the stock, plunge, 32 cut
    // points (the first is the plunge target), retract.
    assert_eq!(m[0].to.p, Vec3::new(-4.0, 3.0, 5.0));
    assert_eq!(m[1].to.p, Vec3::new(-4.0, 3.0, 1.0));
    assert_eq!(
        m[2].kind,
        MoveKind::Feed {
            f: 300.0,
            class: FeedClass::Plunge
        }
    );
    assert_eq!(m[2].to.p, Vec3::new(-4.0, 3.0, -1.0));
    assert!(m[3..33].iter().all(|m| m.kind
        == MoveKind::Feed {
            f: 1200.0,
            class: FeedClass::Cut
        }));
    assert_eq!(m.len(), 35);
    assert_eq!(m[34].kind, MoveKind::Rapid);
    assert_eq!(m[34].to.p, Vec3::new(-4.0, 57.0, 5.0));
}

#[test]
fn one_way_and_several_levels_retract_between_chains() {
    let (p, _, chains) = program(serde_json::json!({
        "kind": { "facing": { "pattern": "one_way" } },
        "heights": { "step_down": 0.5 }
    }));
    // Depth 1 at 0.5 per level: 2 levels of 16 one-way passes.
    assert_eq!(chains.len(), 32);
    assert_rapid_policy(&p, Vec3::new(0.0, 0.0, 5.0), 5.0, -0.5);
    // Level 1 descends to 1 mm above the stock top, level 2 to 1 mm above level 1.
    let descents: Vec<f64> = moves(&p)
        .windows(2)
        .filter(|w| w[1].kind == MoveKind::Rapid && w[1].to.p.z < w[0].to.p.z)
        .map(|w| w[1].to.p.z)
        .collect();
    assert_eq!(descents.len(), 32);
    assert!(descents[..16].iter().all(|&z| z == 1.0));
    assert!(descents[16..].iter().all(|&z| z == 0.5));
}

#[test]
fn unsupported_linking_is_an_error() {
    let tp = Toolpath {
        axis: UnitVec3::Z,
        chains: vec![],
        reorder: false,
    };
    let mut params = LinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 1.0,
            plunge: 1.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
    };
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    assert!(link(&tp, &params, start).is_ok());
    params.linking.entry = Entry::Ramp { angle: 3.0 };
    let e = link(&tp, &params, start).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("unsupported", "/setups/0/operations/0/linking/entry")
    );
    params.linking = Linking {
        retract: Retract::KeepDown,
        ..Linking::default()
    };
    assert_eq!(
        link(&tp, &params, start).unwrap_err().pointer,
        "/setups/0/operations/0/linking/retract"
    );
    params.linking = Linking::default();
    let tilted = Toolpath {
        axis: UnitVec3::X,
        chains: vec![],
        reorder: false,
    };
    assert_eq!(
        link(&tilted, &params, start).unwrap_err().code,
        "unsupported_axis_mode"
    );
}

#[test]
fn safe_z_must_clear_the_material() {
    let tp = Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            points: vec![Vec3::new(0.0, 0.0, -1.0), Vec3::new(10.0, 0.0, -1.0)],
            material_top: 4.5,
            enters_material: false,
            dwell: None,
            group: 0,
        }],
        reorder: false,
    };
    let params = LinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 1.0,
            plunge: 1.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
    };
    let e = link(
        &tp,
        &params,
        Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z),
    )
    .unwrap_err();
    assert_eq!(e.pointer, "/setups/0/clearance/plane/safe_z");
}

#[test]
fn a_start_above_or_below_safe_z_moves_along_the_axis_first() {
    let tp = Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            points: vec![Vec3::new(10.0, 0.0, -1.0), Vec3::new(20.0, 0.0, -1.0)],
            material_top: 0.0,
            enters_material: false,
            dwell: None,
            group: 0,
        }],
        reorder: false,
    };
    let params = LinkParams {
        op_pointer: "/o".into(),
        setup_pointer: "/s".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
    };
    for z in [50.0, 2.0] {
        let l = link(&tp, &params, Pose::new(Vec3::new(0.0, 0.0, z), UnitVec3::Z)).unwrap();
        let first = match &l.items[0] {
            Item::Move(m) => m.to.p,
            other => panic!("{other:?}"),
        };
        assert_eq!(first, Vec3::new(0.0, 0.0, 5.0));
        assert_eq!(l.end.p, Vec3::new(20.0, 0.0, 5.0));
    }
}

/// A drilled hole (one point per chain) links to: up, across, rapid down to 1 mm above the
/// material, plunge, dwell, straight up.
#[test]
fn a_drill_chain_plunges_dwells_and_retracts() {
    let tp = Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            points: vec![Vec3::new(10.0, 10.0, -8.0)],
            material_top: 1.0,
            enters_material: true,
            dwell: Some(0.5),
            group: 0,
        }],
        reorder: false,
    };
    let params = LinkParams {
        op_pointer: "/o".into(),
        setup_pointer: "/s".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
    };
    let l = link(
        &tp,
        &params,
        Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z),
    )
    .unwrap();
    let steps: Vec<String> = l
        .items
        .iter()
        .map(|i| match i {
            Item::Move(m) => format!("{:?} {}", m.kind, m.to.p),
            Item::Dwell { seconds } => format!("dwell {seconds}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        steps,
        [
            "Rapid (10, 10, 5)",
            "Rapid (10, 10, 2)",
            "Feed { f: 50.0, class: Plunge } (10, 10, -8)",
            "dwell 0.5",
            "Rapid (10, 10, 5)",
        ]
    );
}

/// Reorderable groups are visited in a short order, and the chains of a group (the pecks of a
/// hole) stay together and in order.
#[test]
fn groups_are_reordered_and_stay_together() {
    let hole = |x: f64, g: usize| {
        [-4.0, -8.0]
            .into_iter()
            .enumerate()
            .map(move |(k, z)| Chain {
                points: vec![Vec3::new(x, 0.0, z)],
                material_top: if k == 0 { 1.0 } else { -4.0 },
                enters_material: true,
                dwell: None,
                group: g,
            })
    };
    // Holes at x = 30, 10, 20 in that order; from x = 0 the short way is 10, 20, 30.
    let chains: Vec<Chain> = hole(30.0, 0)
        .chain(hole(10.0, 1))
        .chain(hole(20.0, 2))
        .collect();
    let params = LinkParams {
        op_pointer: "/o".into(),
        setup_pointer: "/s".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
    };
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let bottoms = |reorder: bool| -> Vec<(f64, f64)> {
        let tp = Toolpath {
            axis: UnitVec3::Z,
            chains: chains.clone(),
            reorder,
        };
        link(&tp, &params, start)
            .unwrap()
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Move(m) if matches!(m.kind, MoveKind::Feed { .. }) => {
                    Some((m.to.p.x, m.to.p.z))
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        bottoms(true),
        [
            (10.0, -4.0),
            (10.0, -8.0),
            (20.0, -4.0),
            (20.0, -8.0),
            (30.0, -4.0),
            (30.0, -8.0)
        ]
    );
    assert_eq!(
        bottoms(false),
        [
            (30.0, -4.0),
            (30.0, -8.0),
            (10.0, -4.0),
            (10.0, -8.0),
            (20.0, -4.0),
            (20.0, -8.0)
        ]
    );
}
