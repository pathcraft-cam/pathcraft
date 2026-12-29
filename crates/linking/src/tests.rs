use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec2;
use pathcraft_geom::m;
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
        clearance_pointer: format!("{}/clearance/plane/safe_z", ctx.setup_pointer),
        safe_z: ctx.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: ctx.tool.ramp_limit(),
        tool_radius: ctx.tool.effective_diameter() / 2.0,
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
        links: Vec::new(),
    };
    let mut params = LinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 1.0,
            plunge: 1.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
    };
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    assert!(link(&tp, &params, start).is_ok());
    // A ramp steeper than the tool allows, and a helix wider than the tool, are refused.
    params.linking = Linking {
        entry: Entry::Ramp { angle: 20.0 },
        ..Linking::default()
    };
    params.ramp_limit = 10.0;
    assert_eq!(
        link(&tp, &params, start).unwrap_err().pointer,
        "/setups/0/operations/0/linking/entry/ramp/angle"
    );
    params.ramp_limit = 90.0;
    params.linking.entry = Entry::Helix {
        r: 3.0,
        angle: 5.0,
        or_plunge: false,
    };
    assert_eq!(
        link(&tp, &params, start).unwrap_err().pointer,
        "/setups/0/operations/0/linking/entry/helix/r"
    );
    // `minimum` links (M2h.16): without the setup's keep-down rapids it retracts fully.
    params.linking = Linking {
        retract: Retract::Minimum,
        ..Linking::default()
    };
    assert!(link(&tp, &params, start).is_ok());
    params.linking = Linking::default();
    let tilted = Toolpath {
        axis: UnitVec3::X,
        chains: vec![],
        reorder: false,
        links: Vec::new(),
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
            bends: vec![],
            points: vec![Vec3::new(0.0, 0.0, -1.0), Vec3::new(10.0, 0.0, -1.0)],
            material_top: 4.5,
            enters_material: false,
            dwell: None,
            group: 0,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    };
    let params = LinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 1.0,
            plunge: 1.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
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
            bends: vec![],
            points: vec![Vec3::new(10.0, 0.0, -1.0), Vec3::new(20.0, 0.0, -1.0)],
            material_top: 0.0,
            enters_material: false,
            dwell: None,
            group: 0,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    };
    let params = LinkParams {
        op_pointer: "/o".into(),
        clearance_pointer: "/s/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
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
            bends: vec![],
            points: vec![Vec3::new(10.0, 10.0, -8.0)],
            material_top: 1.0,
            enters_material: true,
            dwell: Some(0.5),
            group: 0,
            entry_room: 0.0,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    };
    let params = LinkParams {
        op_pointer: "/o".into(),
        clearance_pointer: "/s/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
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
                bends: vec![],
                points: vec![Vec3::new(x, 0.0, z)],
                material_top: if k == 0 { 1.0 } else { -4.0 },
                enters_material: true,
                dwell: None,
                group: g,
                entry_room: 0.0,
                waste: None,
                lead_room: [0.0, 0.0],
                line_room: [0.0, 0.0],
                feed_scale: Vec::new(),
                power: Vec::new(),
            })
    };
    // Holes at x = 30, 10, 20 in that order; from x = 0 the short way is 10, 20, 30.
    let chains: Vec<Chain> = hole(30.0, 0)
        .chain(hole(10.0, 1))
        .chain(hole(20.0, 2))
        .collect();
    let params = LinkParams {
        op_pointer: "/o".into(),
        clearance_pointer: "/s/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        tool_radius: 3.0,
    };
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let bottoms = |reorder: bool| -> Vec<(f64, f64)> {
        let tp = Toolpath {
            axis: UnitVec3::Z,
            chains: chains.clone(),
            reorder,
            links: Vec::new(),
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

fn entry_params(entry: Entry, ramp_limit: f64) -> LinkParams {
    LinkParams {
        op_pointer: "/o".into(),
        clearance_pointer: "/s/clearance/plane/safe_z".into(),
        safe_z: 5.0,
        feeds: Feeds {
            rpm: 1.0,
            cut: 100.0,
            plunge: 50.0,
            ramp: Some(80.0),
            lead: None,
        },
        linking: Linking {
            entry,
            ..Linking::default()
        },
        ramp_limit,
        tool_radius: 3.0,
    }
}

/// A cut along x at depth -3, entering material, with `room` for a helix.
fn cut(room: f64) -> Toolpath {
    Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            bends: vec![],
            points: vec![Vec3::new(0.0, 0.0, -3.0), Vec3::new(50.0, 0.0, -3.0)],
            material_top: 0.0,
            enters_material: true,
            dwell: None,
            group: 0,
            entry_room: room,
            waste: None,
            lead_room: [0.0, 0.0],
            line_room: [0.0, 0.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    }
}

fn feed_moves(l: &Linked) -> Vec<(FeedClass, Vec3)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            Item::Move(Move {
                kind: MoveKind::Feed { class, .. },
                to,
                ..
            }) => Some((*class, to.p)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_ramp_along_a_chain_that_rises_is_refused() {
    // A 3D pass rising from -3 to -1 within the ramp's reach: ramping down to -3 along it would
    // cut 2 mm below it. A rise beyond the ramp's reach, or a fall, is fine.
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let mut rising = cut(0.0);
    rising.chains[0].points = vec![
        Vec3::new(0.0, 0.0, -3.0),
        Vec3::new(10.0, 0.0, -3.0),
        Vec3::new(20.0, 0.0, -1.0),
    ];
    let p = entry_params(Entry::Ramp { angle: 10.0 }, 90.0);
    let e = link(&rising, &p, start).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("invalid_value", "/o/linking/entry/ramp/angle")
    );
    assert!(e.message.contains("rises to z = -1.000"), "{}", e.message);
    // 4 mm down at 30 degrees needs 6.9 mm: the rise at x = 10..20 lies beyond it.
    assert!(
        link(
            &rising,
            &entry_params(Entry::Ramp { angle: 30.0 }, 90.0),
            start
        )
        .is_ok()
    );
    let mut falling = rising.clone();
    falling.chains[0].points[2].z = -5.0;
    assert!(link(&falling, &p, start).is_ok());
}

#[test]
fn a_tool_that_cannot_plunge_needs_a_ramp_or_helix() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let e = link(&cut(0.0), &entry_params(Entry::Plunge, 0.0), start).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        ("invalid_value", "/o/linking/entry")
    );
    // Ramping at 3° (its limit) works: the descent from 1 mm above the material to -3 runs
    // 4 / tan 3° ≈ 76.3 mm, longer than the 50 mm cut, so it turns back once.
    let l = link(
        &cut(0.0),
        &entry_params(Entry::Ramp { angle: 3.0 }, 3.0),
        start,
    )
    .unwrap();
    let m = feed_moves(&l);
    let ramps: Vec<&(FeedClass, Vec3)> = m.iter().filter(|(c, _)| *c == FeedClass::Ramp).collect();
    assert_eq!(ramps.len(), 2);
    let (s, c) = m::sin_cos_deg(3.0);
    assert!(
        (ramps[0].1 - Vec3::new(50.0, 0.0, 1.0 - 50.0 * s / c)).length() < 1e-12,
        "{}",
        ramps[0].1
    );
    assert_eq!(ramps[1].1.z, -3.0);
    // Then back to the start at depth, then the cut itself.
    let rest: Vec<Vec3> = m.iter().skip(2).map(|x| x.1).collect();
    assert_eq!(rest.first().copied(), Some(Vec3::new(0.0, 0.0, -3.0)));
    assert_eq!(rest.last().copied(), Some(Vec3::new(50.0, 0.0, -3.0)));
    // Ramp moves use the ramp feed.
    assert!(l.items.iter().any(|i| matches!(i, Item::Move(Move { kind: MoveKind::Feed { f, class: FeedClass::Ramp }, .. }) if *f == 80.0)));
}

#[test]
fn a_helix_needs_room_at_the_entry() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let e = link(
        &cut(2.0),
        &entry_params(
            Entry::Helix {
                r: 1.5,
                angle: 5.0,
                or_plunge: false,
            },
            90.0,
        ),
        start,
    )
    .unwrap_err();
    assert_eq!(e.pointer, "/o/linking/entry/helix/r");
    assert!(e.message.contains("needs 3 mm of room"), "{}", e.message);
    let l = link(
        &cut(3.0),
        &entry_params(
            Entry::Helix {
                r: 1.5,
                angle: 5.0,
                or_plunge: false,
            },
            90.0,
        ),
        start,
    )
    .unwrap();
    let m = feed_moves(&l);
    // Down on the helix (ramp class), one flat circle (cut class), then the cut.
    assert!(m.iter().take_while(|x| x.0 == FeedClass::Ramp).count() > 4);
    assert!(
        m.iter()
            .all(|x| (x.1 - Vec3::new(0.0, 1.5, x.1.z)).xy().length() <= 1.5 + 1e-9 || x.1.x > 0.0)
    );
    assert_eq!(m.last().unwrap().1, Vec3::new(50.0, 0.0, -3.0));
}

/// D164 (b): with `or_plunge`, an area without room for the helix is entered with a plunge and
/// an info naming the place, the room and the helix's width, while an area with room keeps the
/// helix; a tool that cannot plunge still gets the error, which says a plunge is not possible
/// either; without `or_plunge` the error stands (an existing job is unchanged).
#[test]
fn a_helix_or_plunge_falls_back_per_area() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let helix = Entry::Helix {
        r: 1.5,
        angle: 5.0,
        or_plunge: true,
    };
    // Two areas: the first with room for the helix, the second (at y = 20) without.
    let mut tp = cut(3.0);
    let mut narrow = tp.chains[0].clone();
    narrow.points = vec![Vec3::new(0.0, 20.0, -3.0), Vec3::new(50.0, 20.0, -3.0)];
    narrow.entry_room = 2.0;
    tp.chains.push(narrow);
    let l = link(&tp, &entry_params(helix.clone(), 90.0), start).unwrap();
    let m = feed_moves(&l);
    // The first area goes down on the helix (ramp class).
    assert!(m.iter().take_while(|x| x.0 == FeedClass::Ramp).count() > 4);
    // The second is entered straight down at its start.
    let plunges: Vec<Vec3> = m
        .iter()
        .filter(|x| x.0 == FeedClass::Plunge)
        .map(|x| x.1)
        .collect();
    assert_eq!(plunges, [Vec3::new(0.0, 20.0, -3.0)], "{m:?}");
    let notes: Vec<&Diagnostic> = l
        .diagnostics
        .iter()
        .filter(|d| d.code == HELIX_PLUNGED)
        .collect();
    assert_eq!(notes.len(), 1, "{:?}", l.diagnostics);
    assert_eq!(notes[0].severity, Severity::Info);
    assert_eq!(notes[0].pointer, "/o/linking/entry/helix/r");
    // Its place: the plunged area's entry, in the operation frame.
    assert_eq!(notes[0].at, Some(Vec3::new(0.0, 20.0, -3.0)));
    let text = &notes[0].message;
    assert!(
        text.contains("2.000 mm of room") && text.contains("needs 3 mm") && text.contains("20"),
        "{text}"
    );

    // A tool that does not cut at its centre: the error, which says why a plunge cannot help.
    let e = link(&tp, &entry_params(helix, 10.0), start).unwrap_err();
    assert_eq!(e.pointer, "/o/linking/entry/helix/r");
    assert!(
        e.message.contains("a plunge is not possible either"),
        "{}",
        e.message
    );

    // Without `or_plunge`: the error, as before.
    let plain = Entry::Helix {
        r: 1.5,
        angle: 5.0,
        or_plunge: false,
    };
    let e = link(&tp, &entry_params(plain, 90.0), start).unwrap_err();
    assert!(e.message.ends_with("(use a ramp)"), "{}", e.message);
}

/// A clockwise square at depth with the waste on the left (an outside climb profile).
fn square_chain(room: f64) -> Toolpath {
    Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            bends: vec![],
            points: vec![
                Vec3::new(0.0, 0.0, -2.0),
                Vec3::new(0.0, 10.0, -2.0),
                Vec3::new(10.0, 10.0, -2.0),
                Vec3::new(10.0, 0.0, -2.0),
                Vec3::new(0.0, 0.0, -2.0),
            ],
            material_top: 0.0,
            enters_material: true,
            dwell: None,
            group: 0,
            entry_room: 0.0,
            waste: Some(pathcraft_geom::Side::Left),
            lead_room: [room, room],
            line_room: [room, room],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    }
}

#[test]
fn arc_leads_run_on_the_waste_side_tangent_to_the_cut() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let mut params = entry_params(Entry::Plunge, 90.0);
    params.linking.lead_in = Some(pathcraft_job::Lead::Arc { r: 2.0 });
    params.linking.lead_out = Some(pathcraft_job::Lead::Arc { r: 2.0 });
    let l = link(&square_chain(3.0), &params, start).unwrap();
    let m = feed_moves(&l);
    let ins: Vec<Vec3> = m
        .iter()
        .filter(|x| x.0 == FeedClass::LeadIn)
        .map(|x| x.1)
        .collect();
    let outs: Vec<Vec3> = m
        .iter()
        .filter(|x| x.0 == FeedClass::LeadOut)
        .map(|x| x.1)
        .collect();
    assert!(!ins.is_empty() && !outs.is_empty());
    // The first move goes up +y; the waste is on its left (-x). The lead-in arc's centre is at
    // (-2, 0); it starts a quarter turn back, at (-2, -2), and ends on the cut's start.
    let plunge = m.iter().find(|x| x.0 == FeedClass::Plunge).unwrap().1;
    assert!(
        (plunge - Vec3::new(-2.0, -2.0, -2.0)).length() < 1e-9,
        "{plunge}"
    );
    assert_eq!(*ins.last().unwrap(), Vec3::new(0.0, 0.0, -2.0));
    // Each lead is one IR arc about its centre on the waste side, counter-clockwise (the waste
    // is on the left), ending on its circle.
    assert_eq!((ins.len(), outs.len()), (1, 1));
    for (class, centre) in [
        (FeedClass::LeadIn, Vec2::new(-2.0, 0.0)),
        (FeedClass::LeadOut, Vec2::new(0.0, -2.0)),
    ] {
        let shape = l
            .items
            .iter()
            .find_map(|i| match i {
                Item::Move(Move {
                    kind: MoveKind::Feed { class: c, .. },
                    shape,
                    ..
                }) if *c == class => Some(*shape),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            shape,
            Shape::Arc {
                center: Vec3::new(centre.x, centre.y, -2.0),
                normal: UnitVec3::Z,
                ccw: true,
                turns: 0
            }
        );
    }
    for (pts, centre) in [(&ins, Vec2::new(-2.0, 0.0)), (&outs, Vec2::new(0.0, -2.0))] {
        for q in pts.iter() {
            assert!(q.x <= 1e-9, "{q}");
            assert!(((q.xy() - centre).length() - 2.0).abs() <= 1e-9, "{q}");
        }
    }
    // The lead-out leaves the last move (-x, ending at the start) the same way: centre (0, -2).
    assert!((outs.last().unwrap().xy() - Vec2::new(-2.0, -2.0)).length() < 1e-9);
    // No room, no waste side: errors.
    let e = link(&square_chain(1.0), &params, start).unwrap_err();
    assert_eq!(e.pointer, "/o/linking/lead_in/arc/r");
    assert!(e.message.contains("room for 1.000 mm"), "{}", e.message);
    let mut no_side = square_chain(3.0);
    no_side.chains[0].waste = None;
    assert!(
        link(&no_side, &params, start)
            .unwrap_err()
            .message
            .contains("no waste side")
    );
}

#[test]
fn line_leads_extend_the_end_moves() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let mut params = entry_params(Entry::Plunge, 90.0);
    params.linking.lead_in = Some(pathcraft_job::Lead::Line { length: 2.0 });
    params.linking.lead_out = Some(pathcraft_job::Lead::Line { length: 2.5 });
    let l = link(&square_chain(3.0), &params, start).unwrap();
    let m = feed_moves(&l);
    // The first move runs up +y from (0, 0): the lead-in comes up the same line from (0, -2),
    // where the tool plunges; the last move runs -x into (0, 0): the lead-out goes on to
    // (-2.5, 0).
    let plunge = m.iter().find(|x| x.0 == FeedClass::Plunge).unwrap().1;
    assert_eq!(plunge, Vec3::new(0.0, -2.0, -2.0));
    let ins: Vec<Vec3> = m
        .iter()
        .filter(|x| x.0 == FeedClass::LeadIn)
        .map(|x| x.1)
        .collect();
    assert_eq!(ins, [Vec3::new(0.0, 0.0, -2.0)]);
    let outs: Vec<Vec3> = m
        .iter()
        .filter(|x| x.0 == FeedClass::LeadOut)
        .map(|x| x.1)
        .collect();
    assert_eq!(outs, [Vec3::new(-2.5, 0.0, -2.0)]);
    // Longer than the room the strategy measured: an error naming the room.
    let e = link(&square_chain(1.0), &params, start).unwrap_err();
    assert_eq!(e.pointer, "/o/linking/lead_in/line/length");
    assert!(e.message.contains("room for 1.000 mm"), "{}", e.message);
}

/// A half circle of radius 10 about the origin at depth -3, clockwise from (0, 10) to
/// (0, -10), with the waste on the left (outside the circle).
fn half_circle() -> Toolpath {
    Toolpath {
        axis: UnitVec3::Z,
        chains: vec![Chain {
            points: vec![Vec3::new(0.0, 10.0, -3.0), Vec3::new(0.0, -10.0, -3.0)],
            bends: vec![Bend::Arc {
                center: Vec3::new(0.0, 0.0, -3.0),
                ccw: false,
            }],
            material_top: 0.0,
            enters_material: true,
            dwell: None,
            group: 0,
            entry_room: 0.0,
            waste: Some(Side::Left),
            lead_room: [2.0, 2.0],
            line_room: [5.0, 5.0],
            feed_scale: Vec::new(),
            power: Vec::new(),
        }],
        reorder: false,
        links: Vec::new(),
    }
}

/// The chain's arcs become IR arcs; leads are tangent to them, and a ramp along one is a helix
/// on its circle.
#[test]
fn arcs_of_a_chain_are_ir_arcs_with_tangent_leads_and_ramps() {
    let start = Pose::new(Vec3::new(0.0, 10.0, 5.0), UnitVec3::Z);
    let mut params = entry_params(Entry::Plunge, 90.0);
    let l = link(&half_circle(), &params, start).unwrap();
    let cut = l
        .items
        .iter()
        .find_map(|i| match i {
            Item::Move(Move {
                kind:
                    MoveKind::Feed {
                        class: FeedClass::Cut,
                        ..
                    },
                shape,
                to,
                ..
            }) => Some((*shape, to.p)),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        cut,
        (
            Shape::Arc {
                center: Vec3::new(0.0, 0.0, -3.0),
                normal: UnitVec3::Z,
                ccw: false,
                turns: 0
            },
            Vec3::new(0.0, -10.0, -3.0)
        )
    );
    // Lead arcs on the waste side, tangent to the circle: their centres lie on its radius.
    params.linking.lead_in = Some(Lead::Arc { r: 2.0 });
    params.linking.lead_out = Some(Lead::Line { length: 5.0 });
    let l = link(&half_circle(), &params, start).unwrap();
    let lead_in = l
        .items
        .iter()
        .find_map(|i| match i {
            Item::Move(Move {
                kind:
                    MoveKind::Feed {
                        class: FeedClass::LeadIn,
                        ..
                    },
                shape: Shape::Arc { center, .. },
                ..
            }) => Some(*center),
            _ => None,
        })
        .unwrap();
    assert!((Vec2::new(lead_in.x, lead_in.y) - Vec2::new(0.0, 12.0)).length() < 1e-12);
    // The line lead leaves along the tangent at the end, (-1, 0) clockwise at (0, -10).
    let out = feed_moves(&l)
        .into_iter()
        .rfind(|(c, _)| *c == FeedClass::LeadOut)
        .unwrap();
    assert!((out.1 - Vec3::new(-5.0, -10.0, -3.0)).length() < 1e-12);
    // A ramp at 10° along the arc: one helix on its circle, then back the other way.
    let params = entry_params(Entry::Ramp { angle: 10.0 }, 90.0);
    let l = link(&half_circle(), &params, start).unwrap();
    let ramps: Vec<(Shape, Vec3)> = l
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(Move {
                kind: MoveKind::Feed { class, .. },
                shape,
                to,
                ..
            }) if *class == FeedClass::Ramp => Some((*shape, to.p)),
            _ => None,
        })
        .collect();
    assert_eq!(ramps.len(), 1);
    assert!(matches!(ramps[0].0, Shape::Arc { ccw: false, .. }));
    assert!((Vec2::new(ramps[0].1.x, ramps[0].1.y).length() - 10.0).abs() < 1e-9);
    assert_eq!(ramps[0].1.z, -3.0);
    // The IR is valid: every arc starts and ends on its circle.
    let program = Program {
        setup: "s".into(),
        blocks: vec![Block {
            source: OpRef {
                op_id: "o".into(),
                region: None,
            },
            axis_mode: AxisMode::Fixed,
            items: [
                vec![
                    Item::ToolChange {
                        tool: "t".into(),
                        number: 1,
                    },
                    Item::Spindle {
                        rpm: 1000.0,
                        dir: SpindleDir::Cw,
                    },
                ],
                l.items.clone(),
            ]
            .concat(),
        }],
    };
    pathcraft_ir::validate(&program, start).unwrap();
}

/// A chain whose bends do not fit its points is an error, not a guess.
#[test]
fn bends_that_do_not_fit_the_points_are_an_error() {
    let mut tp = half_circle();
    tp.chains[0].bends.push(Bend::Straight);
    let start = Pose::new(Vec3::new(0.0, 10.0, 5.0), UnitVec3::Z);
    let e = link(&tp, &entry_params(Entry::Plunge, 90.0), start).unwrap_err();
    assert_eq!(e.code, "invalid_value");
}

/// A chain that ends with a move up along the axis (a waterline loop's exit) feeds that move at
/// the plunge feed, and the other moves at the cut feed; a move down along the axis inside a
/// chain stays a cut.
#[test]
fn a_chain_leaves_the_material_up_the_axis_at_the_plunge_feed() {
    let mut tp = cut(0.0);
    tp.chains[0].points = vec![
        Vec3::new(0.0, 0.0, -3.0),
        Vec3::new(50.0, 0.0, -3.0),
        Vec3::new(50.0, 0.0, -4.0),
        Vec3::new(50.0, 0.0, 0.0),
    ];
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let l = link(&tp, &entry_params(Entry::Plunge, 90.0), start).unwrap();
    let feeds: Vec<(MoveKind, Vec3)> = l
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some((m.kind, m.to.p)),
            _ => None,
        })
        .collect();
    let plunge = MoveKind::Feed {
        f: 50.0,
        class: FeedClass::Plunge,
    };
    let cut = MoveKind::Feed {
        f: 100.0,
        class: FeedClass::Cut,
    };
    let tail: Vec<(MoveKind, Vec3)> = feeds[feeds.len() - 4..].to_vec();
    assert_eq!(
        tail,
        vec![
            (cut, Vec3::new(50.0, 0.0, -3.0)),
            (cut, Vec3::new(50.0, 0.0, -4.0)),
            (plunge, Vec3::new(50.0, 0.0, 0.0)),
            (MoveKind::Rapid, Vec3::new(50.0, 0.0, 5.0)),
        ]
    );
}

/// The feed and class of every feed move, in order.
fn feeds_of(l: &Linked) -> Vec<(FeedClass, f64)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            Item::Move(Move {
                kind: MoveKind::Feed { class, f },
                ..
            }) => Some((*class, *f)),
            _ => None,
        })
        .collect()
}

#[test]
fn each_chain_move_runs_at_the_cut_feed_times_its_scale_and_nothing_else_changes() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let mut params = entry_params(Entry::Plunge, 90.0);
    params.linking.lead_in = Some(pathcraft_job::Lead::Arc { r: 2.0 });
    params.linking.lead_out = Some(pathcraft_job::Lead::Line { length: 1.0 });
    let plain = link(&square_chain(3.0), &params, start).unwrap();
    let mut scaled = square_chain(3.0);
    scaled.chains[0].feed_scale = vec![0.5, 1.0, 2.0, 0.25];
    let l = link(&scaled, &params, start).unwrap();
    // The same moves; only the cut feeds differ.
    assert_eq!(l.items.len(), plain.items.len());
    for (a, b) in l.items.iter().zip(&plain.items) {
        match (a, b) {
            (Item::Move(a), Item::Move(b)) => {
                assert_eq!((a.to, a.shape), (b.to, b.shape));
            }
            _ => assert_eq!(a, b),
        }
    }
    assert_eq!(
        feeds_of(&l),
        vec![
            (FeedClass::Plunge, 50.0),
            (FeedClass::LeadIn, 100.0),
            (FeedClass::Cut, 50.0),
            (FeedClass::Cut, 100.0),
            (FeedClass::Cut, 200.0),
            (FeedClass::Cut, 25.0),
            (FeedClass::LeadOut, 100.0),
        ]
    );
    // An empty scale is the cut feed itself, bit for bit.
    assert!(
        feeds_of(&plain)
            .iter()
            .filter(|x| x.0 == FeedClass::Cut)
            .all(|x| x.1 == 100.0)
    );
}

#[test]
fn a_ramp_and_a_helix_keep_their_own_feeds_under_a_scale() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    for entry in [
        Entry::Ramp { angle: 10.0 },
        Entry::Helix {
            r: 1.5,
            angle: 5.0,
            or_plunge: false,
        },
    ] {
        let mut tp = cut(3.0);
        tp.chains[0].feed_scale = vec![2.0];
        let l = link(&tp, &entry_params(entry.clone(), 90.0), start).unwrap();
        let f = feeds_of(&l);
        // Entries at the ramp feed or the plain cut feed; the chain's one move, last, scaled.
        assert_eq!(f.last(), Some(&(FeedClass::Cut, 200.0)), "{entry:?}");
        for (class, feed) in &f[..f.len() - 1] {
            assert!(
                (*class == FeedClass::Ramp && *feed == 80.0)
                    || (*class == FeedClass::Cut && *feed == 100.0),
                "{entry:?}: {f:?}"
            );
        }
    }
}

#[test]
fn a_malformed_feed_scale_is_an_error_not_a_guess() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let params = entry_params(Entry::Plunge, 90.0);
    for bad in [
        vec![1.0, 1.0],
        vec![f64::NAN],
        vec![f64::INFINITY],
        vec![0.0],
        vec![-1.0],
    ] {
        let mut tp = cut(3.0);
        tp.chains[0].feed_scale = bad.clone();
        let e = link(&tp, &params, start).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{bad:?}");
        assert!(e.message.contains("feed scales"), "{}", e.message);
    }
}

#[test]
fn a_lasers_chain_is_unsupported_and_its_power_never_dropped() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let params = entry_params(Entry::Plunge, 90.0);
    // The same chain links as a cutter's; with a beam power on its move it is refused whole,
    // the beam off (0) included.
    link(&cut(3.0), &params, start).unwrap();
    for power in [0.0, 0.6, 1.0] {
        let mut tp = cut(3.0);
        tp.chains[0].power = vec![power];
        assert!(tp.chains[0].is_laser());
        let e = link(&tp, &params, start).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{power}");
        assert_eq!(e.pointer, params.op_pointer);
        assert!(e.message.contains("laser"), "{}", e.message);
    }
}

#[test]
fn a_malformed_beam_power_is_an_error_not_a_guess() {
    let start = Pose::new(Vec3::new(0.0, 0.0, 5.0), UnitVec3::Z);
    let params = entry_params(Entry::Plunge, 90.0);
    for bad in [
        vec![0.5, 0.5],
        vec![f64::NAN],
        vec![f64::INFINITY],
        vec![-0.1],
        vec![1.1],
    ] {
        let mut tp = cut(3.0);
        tp.chains[0].power = bad.clone();
        let e = link(&tp, &params, start).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{bad:?}");
        assert!(e.message.contains("beam powers"), "{}", e.message);
    }
}

/// A profile with tabs, from the job to the linked moves: below the tab top no feed move
/// enters a tab's span, and a lead beside a tab (which would run back over the tab, or into
/// its stock side) is refused with the room it has: none.
#[test]
fn no_cut_below_the_tab_top_enters_a_tab() {
    use pathcraft_geom::Polyline;
    use pathcraft_geom::Vertex;
    let m = Machine::from_json(MACHINE).unwrap();
    let json = job_json(serde_json::json!({
        "kind": { "profile": { "tabs": { "count": 2, "width": 9, "height": 2 } } },
        "heights": { "bottom": -6 }
    }))
    .replace("part.stl", "part.dxf")
    .replace("\"format\":\"stl\"", "\"format\":\"dxf\"");
    let job = Job::from_json(&json, &BTreeMap::from([(m.id.clone(), m)])).unwrap();
    let part = Aabb3 {
        min: Vec3::new(0.0, 0.0, 0.0),
        max: Vec3::new(100.0, 60.0, 20.0),
    };
    let mut ctx = Context::from_job(&job, 0, 0, &|id| (id == "block").then_some(part)).unwrap();
    // A 40 x 20 plate in the middle of the 100 x 60 stock.
    let plate = Polyline::new(
        [(30.0, 20.0), (70.0, 20.0), (70.0, 40.0), (30.0, 40.0)]
            .iter()
            .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
            .collect(),
        true,
    )
    .unwrap();
    ctx.planar = Some(vec![plate]);
    let op = &job.setups[0].operations[0];
    let start = Pose::new(Vec3::new(0.0, 0.0, ctx.safe_z), UnitVec3::Z);
    let mut params = LinkParams {
        op_pointer: ctx.op_pointer.clone(),
        clearance_pointer: format!("{}/clearance/plane/safe_z", ctx.setup_pointer),
        safe_z: ctx.safe_z,
        feeds: op.feeds,
        linking: op.linking.clone(),
        ramp_limit: ctx.tool.ramp_limit(),
        tool_radius: ctx.tool.effective_diameter() / 2.0,
    };
    let plan = pathcraft_strategy::plan(&op.kind, &ctx).unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    let linked = link(&plan.toolpath, &params, start).unwrap();
    // The tabs: in the middle of the short sides, on the tool-centre lines 3.001 mm outside
    // them, 9 mm long; their top 2 mm above the bottom.
    let bottom = plan
        .toolpath
        .chains
        .iter()
        .flat_map(|c| &c.points)
        .map(|p| p.z)
        .fold(f64::INFINITY, f64::min);
    let in_a_tab = |p: Vec3| {
        ((p.x - 26.999).abs() < 1e-6 || (p.x - 73.001).abs() < 1e-6)
            && p.y > 25.5 + 1e-6
            && p.y < 34.5 - 1e-6
    };
    let mut last: Option<Vec3> = None;
    let mut deep = 0;
    for i in &linked.items {
        let Item::Move(mv) = i else { continue };
        let to = mv.to.p;
        if let (Some(from), MoveKind::Feed { .. }) = (last, &mv.kind)
            && from.z < bottom + 2.0 - 1e-9
            && to.z < bottom + 2.0 - 1e-9
        {
            deep += 1;
            // Every point of the move, in steps of a tenth of a millimetre.
            let n = ((to - from).length() / 0.1).ceil().max(1.0) as usize;
            for k in 0..=n {
                let q = from + (to - from) * (k as f64 / n as f64);
                assert!(!in_a_tab(q), "a cut at depth passes {q:?}");
            }
        }
        last = Some(to);
    }
    assert!(deep > 4, "{deep} moves below the tab top");
    // Leads beside the tabs have no room, and linking refuses them; asked of the strategy,
    // the plan is refused with the tabs as the reason.
    for lead in [
        pathcraft_job::Lead::Line { length: 2.0 },
        pathcraft_job::Lead::Arc { r: 2.0 },
    ] {
        params.linking.lead_in = Some(lead);
        params.linking.lead_out = None;
        let e = link(&plan.toolpath, &params, start).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE);
        assert!(e.pointer.contains("/linking/lead_in/"), "{e:?}");
        assert!(e.message.contains("room for 0.000 mm"), "{}", e.message);
    }
    ctx.wants_leads = true;
    let e = pathcraft_strategy::plan(&op.kind, &ctx).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("tab"), "{}", e.message);
}

// ---- Keep-down links (M2g.1) ----

/// A chain on a surface: from `a` to `b`, then its exit straight up to z = 10.
fn surface_chain(a: Vec3, b: Vec3, group: usize) -> Chain {
    Chain {
        points: vec![a, b, Vec3::new(b.x, b.y, 10.0)],
        bends: vec![],
        material_top: 10.0,
        enters_material: true,
        dwell: None,
        group,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0, 0.0],
        line_room: [0.0, 0.0],
        feed_scale: Vec::new(),
        power: Vec::new(),
    }
}

/// Two chains 4 mm apart with a link offered between them over a ridge (up 1 mm and down).
fn linked_pair(descent: f64) -> Toolpath {
    let a = surface_chain(Vec3::new(0.0, 0.0, 2.0), Vec3::new(10.0, 0.0, 2.0), 0);
    let b = surface_chain(
        Vec3::new(14.0, 0.0, 2.0 - descent),
        Vec3::new(24.0, 0.0, 2.0),
        1,
    );
    Toolpath {
        axis: UnitVec3::Z,
        chains: vec![a, b],
        reorder: false,
        links: vec![pathcraft_strategy::Link {
            after: 0,
            exit: 1,
            points: vec![
                Vec3::new(12.0, 0.0, 3.0),
                Vec3::new(14.0, 0.0, 2.0 - descent),
            ],
        }],
    }
}

fn keep_down_params() -> LinkParams {
    LinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/plane/safe_z".into(),
        safe_z: 15.0,
        feeds: Feeds {
            rpm: 10000.0,
            cut: 1500.0,
            plunge: 300.0,
            ramp: None,
            lead: None,
        },
        linking: Linking {
            retract: Retract::KeepDown,
            ..Linking::default()
        },
        ramp_limit: 90.0,
        tool_radius: 3.0,
    }
}

/// Rapids up along the axis (the linked moves start at `start_pose`, above them all).
fn retracts(items: &[Item]) -> usize {
    let mut z = f64::INFINITY;
    let mut n = 0;
    for it in items {
        if let Item::Move(m) = it {
            if m.kind == MoveKind::Rapid && m.to.p.z > z {
                n += 1;
            }
            z = m.to.p.z;
        }
    }
    n
}

fn start_pose() -> Pose {
    Pose::new(Vec3::new(0.0, 0.0, 15.0), UnitVec3::Z)
}

#[test]
fn keep_down_takes_the_offered_link_in_place_of_the_exit_retract_and_entry() {
    let tp = linked_pair(0.5);
    let p = keep_down_params();
    let out = link(&tp, &p, start_pose()).unwrap();
    let moves: Vec<&Move> = out
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m),
            _ => None,
        })
        .collect();
    let to: Vec<Vec3> = moves.iter().map(|m| m.to.p).collect();
    // Down to the first chain, along it, the link, along the second, its exit and the retract.
    assert_eq!(
        to,
        vec![
            Vec3::new(0.0, 0.0, 11.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(10.0, 0.0, 2.0),
            Vec3::new(12.0, 0.0, 3.0),
            Vec3::new(14.0, 0.0, 1.5),
            Vec3::new(24.0, 0.0, 2.0),
            Vec3::new(24.0, 0.0, 10.0),
            Vec3::new(24.0, 0.0, 15.0),
        ]
    );
    // Up the ridge at the cut feed, down it at the plunge feed of the plunge entry.
    let link_at = |f| MoveKind::Feed {
        f,
        class: FeedClass::Link,
    };
    assert_eq!(moves[3].kind, link_at(1500.0));
    assert_eq!(moves[4].kind, link_at(300.0));
    assert_eq!(retracts(&out.items), 1);
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    // With a ramp entry the descent runs at the ramp feed.
    let mut ramped = keep_down_params();
    ramped.linking.entry = Entry::Ramp { angle: 60.0 };
    ramped.feeds.ramp = Some(500.0);
    let mut above = tp.clone();
    for c in &mut above.chains {
        c.enters_material = false;
    }
    let out = link(&above, &ramped, start_pose()).unwrap();
    let kinds: Vec<MoveKind> = out
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m.kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds[4], link_at(500.0));
    // Without keep-down the same toolpath retracts between the chains.
    let mut full = keep_down_params();
    full.linking.retract = Retract::Full;
    assert_eq!(retracts(&link(&tp, &full, start_pose()).unwrap().items), 2);
}

#[test]
fn a_link_beyond_the_budget_below_its_ends_or_too_steep_retracts() {
    let p = keep_down_params();
    assert_eq!(keep_down_budget(3.0), 18.0);
    // Ends 4 mm apart: within a 6 mm tool's budget, beyond a 0.5 mm tool's (3 mm).
    let mut small = keep_down_params();
    small.tool_radius = 0.25;
    assert_eq!(
        retracts(&link(&linked_pair(0.5), &small, start_pose()).unwrap().items),
        2
    );
    // The link's last move descends 3.5 mm over 2 mm (about 60°): a tool that ramps at 45°
    // at most retracts, one that ramps at 70° stays down.
    // (The chains start above the material here, so such a tool may feed down onto them.)
    let above = |descent: f64| {
        let mut tp = linked_pair(descent);
        for c in &mut tp.chains {
            c.enters_material = false;
        }
        tp
    };
    let mut ramping = keep_down_params();
    ramping.ramp_limit = 45.0;
    assert_eq!(
        retracts(&link(&above(0.5), &ramping, start_pose()).unwrap().items),
        1
    );
    let steep = above(3.0);
    let refused = link(&steep, &ramping, start_pose()).unwrap();
    assert_eq!(retracts(&refused.items), 2);
    assert_eq!(refused.diagnostics.len(), 1);
    assert_eq!(refused.diagnostics[0].code, KEEP_DOWN_RETRACTS);
    assert!(
        refused.diagnostics[0]
            .message
            .contains("1 where the link descends more steeply than the entry allows (45°)"),
        "{}",
        refused.diagnostics[0].message
    );
    ramping.ramp_limit = 70.0;
    assert_eq!(
        retracts(&link(&steep, &ramping, start_pose()).unwrap().items),
        1
    );
    // A ramp entry's angle bounds the descent within the tool's limit.
    ramping.linking.entry = Entry::Ramp { angle: 30.0 };
    assert_eq!(
        retracts(&link(&steep, &ramping, start_pose()).unwrap().items),
        2
    );
    // A link that dips below both its ends (down to a floor beside a wall) is refused; one
    // within the tolerance below the lower end is taken.
    let mut deep = linked_pair(0.5);
    deep.links[0]
        .points
        .insert(1, Vec3::new(13.0, 0.0, 1.5 - 2.0 * KEEP_DOWN_BELOW));
    let out = link(&deep, &p, start_pose()).unwrap();
    assert_eq!(retracts(&out.items), 2);
    assert!(
        out.diagnostics[0]
            .message
            .contains("1 where the link would dip below both of its ends"),
        "{}",
        out.diagnostics[0].message
    );
    deep.links[0].points[1].z = 1.5 - 0.5 * KEEP_DOWN_BELOW;
    assert_eq!(retracts(&link(&deep, &p, start_pose()).unwrap().items), 1);
    // The moves a link replaces must go straight up.
    let mut slanted = linked_pair(0.5);
    slanted.chains[0].points[2].x = 10.5;
    assert_eq!(
        retracts(&link(&slanted, &p, start_pose()).unwrap().items),
        2
    );
    // A link that does not end on the next chain's start, or with a non-finite point, is not
    // taken.
    let mut off = linked_pair(0.5);
    off.links[0].points[1].z = 1.6;
    assert_eq!(retracts(&link(&off, &p, start_pose()).unwrap().items), 2);
    let mut nan = linked_pair(0.5);
    nan.links[0].points[0].z = f64::NAN;
    assert_eq!(retracts(&link(&nan, &p, start_pose()).unwrap().items), 2);
    // An exit longer than the chain, or a link after the last chain, is ignored.
    let mut long = linked_pair(0.5);
    long.links[0].exit = 3;
    assert_eq!(retracts(&link(&long, &p, start_pose()).unwrap().items), 2);
    let mut last = linked_pair(0.5);
    last.links[0].after = 1;
    assert_eq!(retracts(&link(&last, &p, start_pose()).unwrap().items), 2);
}

#[test]
fn keep_down_retracts_where_chains_are_reordered_or_have_leads_or_a_dwell() {
    let p = keep_down_params();
    let mut reordered = linked_pair(0.5);
    reordered.reorder = true;
    assert_eq!(
        retracts(&link(&reordered, &p, start_pose()).unwrap().items),
        2
    );
    let mut dwell = linked_pair(0.5);
    dwell.chains[0].dwell = Some(1.0);
    assert_eq!(retracts(&link(&dwell, &p, start_pose()).unwrap().items), 2);
    // A lead needs room the surface chains do not give: refused as before.
    let mut leads = keep_down_params();
    leads.linking.lead_in = Some(Lead::Line { length: 1.0 });
    assert!(link(&linked_pair(0.5), &leads, start_pose()).is_err());
}

#[test]
fn keep_down_without_links_retracts_and_says_so() {
    // An operation that offers no links (a pocket, a profile, Z-level...) retracts fully, and an
    // info counts the moves and names the reason (AGENTS.md rule 2).
    let p = keep_down_params();
    let mut none = linked_pair(0.5);
    none.links.clear();
    let out = link(&none, &p, start_pose()).unwrap();
    assert_eq!(retracts(&out.items), 2);
    assert_eq!(out.diagnostics.len(), 1);
    let d = &out.diagnostics[0];
    assert_eq!(
        (d.code, d.severity, d.pointer.as_str()),
        (
            KEEP_DOWN_RETRACTS,
            Severity::Info,
            "/setups/0/operations/0/linking/retract"
        )
    );
    assert!(
        d.message.starts_with(
            "keep_down: the tool retracts fully between 1 of 1 pairs of cuts: 1 where the \
             operation offers no link"
        ),
        "{}",
        d.message
    );
    let mut reordered = linked_pair(0.5);
    reordered.reorder = true;
    let out = link(&reordered, &p, start_pose()).unwrap();
    assert!(
        out.diagnostics[0]
            .message
            .contains("the link joins cuts of two groups that linking reorders"),
        "{}",
        out.diagnostics[0].message
    );
    // Without keep-down, or with one chain, nothing to say.
    let mut full = keep_down_params();
    full.linking.retract = Retract::Full;
    assert!(
        link(&none, &full, start_pose())
            .unwrap()
            .diagnostics
            .is_empty()
    );
    let mut one = none.clone();
    one.chains.truncate(1);
    assert!(link(&one, &p, start_pose()).unwrap().diagnostics.is_empty());
}

// ---- Links within a group under reorder ----

/// Group 1 far out first, then group 0 near the start: two chains with a link between them.
/// Linking takes group 0 first (it is nearer), so the link moves from chain 1 to the front.
fn reordered_groups() -> Toolpath {
    let far = surface_chain(Vec3::new(60.0, 0.0, 2.0), Vec3::new(70.0, 0.0, 2.0), 1);
    let mut tp = linked_pair(0.5);
    for c in &mut tp.chains {
        c.group = 0;
    }
    tp.chains.insert(0, far);
    tp.reorder = true;
    tp.links[0].after = 1;
    tp
}

#[test]
fn a_reordered_group_keeps_the_links_within_it() {
    let tp = reordered_groups();
    let p = keep_down_params();
    let out = link(&tp, &p, start_pose()).unwrap();
    let to: Vec<Vec3> = out
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m.to.p),
            _ => None,
        })
        .collect();
    // Group 0 first (it starts at the start pose), linked down; then group 1 after a retract.
    assert_eq!(to[0], Vec3::new(0.0, 0.0, 11.0));
    assert!(to.contains(&Vec3::new(12.0, 0.0, 3.0)), "{to:?}");
    assert_eq!(retracts(&out.items), 2);
    // Only the move to the other group retracts (it has no link).
    assert_eq!(out.diagnostics.len(), 1);
    assert!(
        out.diagnostics[0]
            .message
            .starts_with("keep_down: the tool retracts fully between 1 of 2 pairs of cuts: 1 where the operation offers no link"),
        "{}",
        out.diagnostics[0].message
    );
    // The same link with the chains in their given order takes the same moves.
    let mut kept = tp.clone();
    kept.reorder = false;
    kept.chains.rotate_left(1);
    kept.links[0].after = 0;
    let given = link(&kept, &p, start_pose()).unwrap();
    assert_eq!(given.items, out.items);
    // Without keep-down every chain retracts.
    let mut full = keep_down_params();
    full.linking.retract = Retract::Full;
    assert_eq!(retracts(&link(&tp, &full, start_pose()).unwrap().items), 3);
}

#[test]
fn a_link_across_reordered_groups_is_refused_and_counted() {
    let mut tp = linked_pair(0.5);
    tp.reorder = true;
    let out = link(&tp, &keep_down_params(), start_pose()).unwrap();
    assert_eq!(retracts(&out.items), 2);
    assert_eq!(out.diagnostics.len(), 1);
    assert!(
        out.diagnostics[0]
            .message
            .contains("1 where the link joins cuts of two groups that linking reorders"),
        "{}",
        out.diagnostics[0].message
    );
    // A link whose chains linking separates (another group between them) does not fit.
    let mut apart = reordered_groups();
    apart.chains.swap(0, 1);
    apart.links[0].after = 0;
    let out = link(&apart, &keep_down_params(), start_pose()).unwrap();
    assert_eq!(retracts(&out.items), 3);
}

#[test]
fn reordered_cuts_without_links_link_as_before() {
    let mut tp = reordered_groups();
    tp.links.clear();
    let p = keep_down_params();
    let out = link(&tp, &p, start_pose()).unwrap();
    let mut full = keep_down_params();
    full.linking.retract = Retract::Full;
    let plain = link(&tp, &full, start_pose()).unwrap();
    assert_eq!(out.items, plain.items);
    assert_eq!(out.diagnostics.len(), 1);
    assert!(
        out.diagnostics[0]
            .message
            .contains("retracts fully between 2 of 2 pairs of cuts because its cuts are reordered"),
        "{}",
        out.diagnostics[0].message
    );
}

// ---- Staying down between the levels of a loop (B3) ----

/// A square loop 10 mm wide starting at (0, 0), at `z`, in group `group`.
fn level_loop(z: f64, group: usize, top: f64) -> Chain {
    let p = |x, y| Vec3::new(x, y, z);
    Chain {
        points: vec![
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 10.0),
            p(0.0, 10.0),
            p(0.0, 0.0),
        ],
        bends: vec![],
        material_top: top,
        enters_material: true,
        dwell: None,
        group,
        entry_room: 0.0,
        waste: Some(pathcraft_geom::Side::Left),
        lead_room: [0.0, 0.0],
        line_room: [0.0, 0.0],
        feed_scale: Vec::new(),
        power: Vec::new(),
    }
}

fn levels_toolpath() -> Toolpath {
    Toolpath {
        axis: UnitVec3::Z,
        chains: vec![level_loop(-2.0, 0, 0.0), level_loop(-4.0, 0, -2.0)],
        reorder: true,
        links: Vec::new(),
    }
}

#[test]
fn keep_down_stays_down_between_the_levels_of_a_closed_loop() {
    let tp = levels_toolpath();
    let mut p = keep_down_params();
    let out = link(&tp, &p, start_pose()).unwrap();
    // One retract, at the end; the second level is entered by a plunge from the first's end.
    assert_eq!(retracts(&out.items), 1);
    let moves: Vec<&Move> = out
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m),
            _ => None,
        })
        .collect();
    let plunge = MoveKind::Feed {
        f: 300.0,
        class: FeedClass::Plunge,
    };
    let after_first = &moves[2 + 4];
    assert_eq!(after_first.to.p, Vec3::new(0.0, 0.0, -4.0));
    assert_eq!(after_first.kind, plunge);
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    // With a ramp entry the descent ramps along the loop from the first level's end.
    p.linking.entry = Entry::Ramp { angle: 10.0 };
    let ramped = link(&tp, &p, start_pose()).unwrap();
    assert_eq!(retracts(&ramped.items), 1);
    let zs: Vec<f64> = ramped
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m.to.p.z),
            _ => None,
        })
        .collect();
    assert!(zs.iter().all(|&z| z >= -4.0 - 1e-9));
    // Without keep-down, or with leads, it retracts between them.
    let mut full = keep_down_params();
    full.linking.retract = Retract::Full;
    assert_eq!(retracts(&link(&tp, &full, start_pose()).unwrap().items), 2);
}

#[test]
fn keep_down_retracts_between_loops_and_where_the_next_level_starts_elsewhere() {
    let p = keep_down_params();
    // Another loop (another group): retract, and the info counts it.
    let mut two = levels_toolpath();
    two.chains[1].group = 1;
    let out = link(&two, &p, start_pose()).unwrap();
    assert_eq!(retracts(&out.items), 2);
    assert!(
        out.diagnostics[0]
            .message
            .contains("retracts fully between 1 of 1 pairs of cuts because its cuts are reordered"),
        "{}",
        out.diagnostics[0].message
    );
    // The next level starting elsewhere (beside a tab), above, or after a dwell: retract.
    let mut shifted = levels_toolpath();
    shifted.chains[1].points.rotate_left(1);
    assert_eq!(
        retracts(&link(&shifted, &p, start_pose()).unwrap().items),
        2
    );
    let mut up = levels_toolpath();
    up.chains.swap(0, 1);
    up.chains[1].material_top = 0.0;
    assert_eq!(retracts(&link(&up, &p, start_pose()).unwrap().items), 2);
    let mut dwell = levels_toolpath();
    dwell.chains[0].dwell = Some(0.5);
    assert_eq!(retracts(&link(&dwell, &p, start_pose()).unwrap().items), 2);
}
