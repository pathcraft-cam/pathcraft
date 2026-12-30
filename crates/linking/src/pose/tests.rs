//! Tests of linking for pose chains: the moves it writes, checked on the machine's chain by
//! `ir::validate_on_chain`, the rapid policy's rotary case, the errors, and the feeds within
//! the joints' rates. `crates/linking/tests/pose_oracle.rs` runs the oracle on linked output.

use super::*;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Block as IrBlock;
use pathcraft_ir::OpRef;
use pathcraft_ir::Program;
use pathcraft_ir::SpindleDir;
use pathcraft_job::Lead;
use pathcraft_kin::Joint;
use pathcraft_kin::Range;

const SAFE_R: f64 = 20.0;

fn joint(name: &str, dir: UnitVec3, kind: JointKind, max_feed: f64) -> Joint {
    Joint {
        name: name.into(),
        dir,
        kind,
        max_feed,
        max_accel: 500.0,
    }
}

/// X, Y, Z and A along X through the origin on the part side (D63), A at 3600 deg/min.
fn machine() -> KinChain {
    let linear = JointKind::Linear { limits: None };
    KinChain::new(
        vec![
            joint("X", UnitVec3::X, linear, 5000.0),
            joint("Y", UnitVec3::Y, linear, 5000.0),
            joint("Z", UnitVec3::Z, linear, 1000.0),
            joint(
                "A",
                UnitVec3::X,
                JointKind::Rotary {
                    pivot: Vec3::ZERO,
                    range: Range::Continuous,
                },
                3600.0,
            ),
        ],
        &["A"],
        &["X", "Y", "Z"],
    )
    .unwrap()
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

/// The radial pose at `x`, `r` from the X axis, where A at `deg` puts a tool standing over
/// the axis (at A +90° the tool axis is workpiece +Y, architecture §12.1).
fn radial(x: f64, r: f64, deg: f64) -> Pose {
    let (s, c) = m::sin_cos_deg(deg);
    Pose::new(v(x, r * s, r * c), UnitVec3::new(v(0.0, s, c)).unwrap())
}

fn point(pose: Pose) -> PosePoint {
    PosePoint::new(pose)
}

fn hinted(pose: Pose, deg: f64) -> PosePoint {
    PosePoint {
        pose,
        hint: vec![JointHint {
            joint: "A".into(),
            deg,
        }],
    }
}

/// A wrapped groove at radius `r` from (x0, a0) to (x1, a1): one helical move about the X
/// axis, the joint turning from a0 to a1 (degrees, less than half a turn apart unless hinted).
fn groove(x0: f64, a0: f64, x1: f64, a1: f64, r: f64) -> PoseChain {
    PoseChain {
        points: vec![hinted(radial(x0, r, a0), a0), hinted(radial(x1, r, a1), a1)],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            // A positive joint turn turns the tool clockwise about +X.
            ccw: a1 < a0,
        }],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    }
}

fn toolpath(chains: Vec<PoseChain>) -> PoseToolpath {
    PoseToolpath {
        chains,
        reorder: false,
    }
}

fn params() -> PoseLinkParams {
    PoseLinkParams {
        op_pointer: "/setups/0/operations/0".into(),
        clearance_pointer: "/setups/0/clearance/cylinder/safe_r".into(),
        safe_r: SAFE_R,
        feeds: Feeds {
            rpm: 18000.0,
            cut: 400.0,
            plunge: 150.0,
            ramp: None,
            lead: None,
        },
        linking: Linking::default(),
        ramp_limit: 90.0,
        wrap_radius: None,
    }
}

/// The setup's start: 30 mm above the axis, A at 0.
fn start() -> PosePoint {
    hinted(Pose::new(v(0.0, 0.0, 30.0), UnitVec3::Z), 0.0)
}

fn program(items: Vec<Item>) -> Program {
    let mut all = vec![
        Item::ToolChange {
            tool: "t1".into(),
            number: 1,
        },
        Item::Spindle {
            rpm: 18000.0,
            dir: SpindleDir::Cw,
        },
    ];
    all.extend(items);
    Program {
        setup: "s".into(),
        blocks: vec![IrBlock {
            source: OpRef {
                op_id: "op".into(),
                region: None,
            },
            axis_mode: AxisMode::Simultaneous,
            items: all,
        }],
    }
}

fn moves(items: &[Item]) -> Vec<&Move> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Move(m) => Some(m),
            _ => None,
        })
        .collect()
}

/// The rapid policy's rotary case on linked output: every rapid runs along the tool axis, or
/// has both ends at the tangent height and is an arc about the joint's line or a line at one
/// tool axis (a turn too small for an arc aside). Returns the number of rapids on the cylinder.
fn assert_rapids_clear(items: &[Item], from: Pose) -> usize {
    let mut at = from;
    let mut on = 0;
    for mv in moves(items) {
        if mv.kind == MoveKind::Rapid {
            let u = mv.to.axis.get();
            let d = mv.to.p - at.p;
            let along = mv.shape == Shape::Line
                && at.axis.approx_eq(mv.to.axis, 1e-12)
                && (d - u * d.dot(u)).length() <= 1e-9;
            let height = |p: Pose| p.p.dot(p.axis.get());
            let on_cylinder = (height(at) - SAFE_R).abs() <= 1e-9
                && (height(mv.to) - SAFE_R).abs() <= 1e-9
                && match mv.shape {
                    Shape::Arc { center, normal, .. } => {
                        center == Vec3::ZERO && normal.approx_eq(UnitVec3::X, 0.0)
                    }
                    Shape::Line => at.axis.approx_eq(mv.to.axis, 1e-9),
                };
            assert!(
                along || on_cylinder,
                "a rapid from {:?} to {:?} ({:?}) leaves the policy",
                at,
                mv.to,
                mv.shape
            );
            if on_cylinder && !along {
                on += 1;
            }
        }
        at = mv.to;
    }
    on
}

fn link(tp: &PoseToolpath) -> PoseLinked {
    link_poses(tp, &params(), &machine(), &start()).unwrap()
}

/// One groove: down onto the cylinder, along X to above the entry, a plunge down the tool
/// axis, the cut, and up the axis again; the block is valid on the chain.
#[test]
fn a_groove_is_entered_down_the_tool_axis_and_left_up_it() {
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 90.0, 9.0)]);
    let l = link(&tp);
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let ms = moves(&l.items);
    let kinds: Vec<_> = ms.iter().map(|m| (m.kind, m.to.p)).collect();
    let plunge = MoveKind::Feed {
        f: 150.0,
        class: FeedClass::Plunge,
    };
    let cut = MoveKind::Feed {
        f: 400.0,
        class: FeedClass::Cut,
    };
    let end = radial(45.0, 9.0, 90.0).p;
    let expect = [
        (MoveKind::Rapid, v(0.0, 0.0, 20.0)),
        (MoveKind::Rapid, v(5.0, 0.0, 20.0)),
        (plunge, v(5.0, 0.0, 9.0)),
        (cut, end),
    ];
    assert_eq!(kinds.len(), 5, "{kinds:?}");
    for ((k, p), (ek, ep)) in kinds.iter().zip(expect.iter()) {
        assert_eq!(k, ek);
        assert!((*p - *ep).length() < 1e-12, "{p} vs {ep}");
    }
    // Up the axis (+Y at A 90°) to the cylinder.
    let (k, p) = kinds[4];
    assert_eq!(k, MoveKind::Rapid);
    assert!((p - v(45.0, 20.0, 0.0)).length() < 1e-12, "{p}");
    assert_eq!(assert_rapids_clear(&l.items, start().pose), 1);
    // The end is on the cylinder, with the joint's angle.
    assert!((l.end.pose.p - v(45.0, 20.0, 0.0)).length() < 1e-12);
    assert_eq!(l.end.hint.len(), 1);
    assert!((l.end.hint[0].deg - 90.0).abs() < 1e-9);
}

/// Between two grooves the link turns the joint the least way and moves along X in one arc
/// about the axis at the tangent height, which carries the angle as its hint.
#[test]
fn a_link_turns_the_joint_and_moves_along_the_axis_on_the_cylinder() {
    let tp = toolpath(vec![
        groove(5.0, 0.0, 45.0, 90.0, 9.0),
        groove(30.0, 30.0, -5.0, 60.0, 9.0),
    ]);
    let l = link(&tp);
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    assert_eq!(assert_rapids_clear(&l.items, start().pose), 2);
    let ms = moves(&l.items);
    // After the first groove's retract: the arc from A 90 to A 30 and X 45 to 30.
    let arc = ms[5];
    assert_eq!(arc.kind, MoveKind::Rapid);
    let Shape::Arc {
        center,
        normal,
        ccw,
        turns,
    } = arc.shape
    else {
        panic!("{:?}", arc.shape)
    };
    assert_eq!(
        (center, normal, ccw, turns),
        (Vec3::ZERO, UnitVec3::X, true, 0)
    );
    assert!((arc.to.p - radial(30.0, 20.0, 30.0).p).length() < 1e-9);
    assert!((arc.hint[0].deg - 30.0).abs() < 1e-9);
    // Then straight down.
    assert!(matches!(
        ms[6].kind,
        MoveKind::Feed {
            class: FeedClass::Plunge,
            ..
        }
    ));
}

/// A hint on a chain's first point sets the turn count: the link turns the joint through a
/// turn and more, an arc with `turns`, and the program stays valid on the chain.
#[test]
fn a_hint_with_whole_turns_makes_the_link_wind_the_joint() {
    let mut second = groove(30.0, 400.0, -5.0, 430.0, 9.0);
    second.bends = vec![PoseBend::Arc {
        center: Vec3::ZERO,
        normal: UnitVec3::X,
        ccw: false,
    }];
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 90.0, 9.0), second]);
    let l = link(&tp);
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let arc = moves(&l.items)[5];
    // From 90° to 400°: 310° the positive way, clockwise about +X, below one whole turn.
    assert!(matches!(
        arc.shape,
        Shape::Arc {
            ccw: false,
            turns: 0,
            ..
        }
    ));
    assert!((l.end.hint[0].deg - 430.0).abs() < 1e-9);
    // Two turns and a bit the other way: −700° from 0 to −610° hinted.
    let first = PoseChain {
        points: vec![
            hinted(radial(5.0, 9.0, -610.0), -610.0),
            hinted(radial(45.0, 9.0, -600.0), -600.0),
        ],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            ccw: false,
        }],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    let l = link(&toolpath(vec![first]));
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let arc = moves(&l.items)[1];
    assert!(
        matches!(
            arc.shape,
            Shape::Arc {
                ccw: true,
                turns: 1,
                ..
            }
        ),
        "{:?}",
        arc.shape
    );
    // A whole number of turns: the arc's ends coincide across the axis.
    let first = PoseChain {
        points: vec![
            hinted(radial(5.0, 9.0, 720.0), 720.0),
            hinted(radial(45.0, 9.0, 740.0), 740.0),
        ],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            ccw: false,
        }],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    let l = link(&toolpath(vec![first]));
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let arc = moves(&l.items)[1];
    assert!(
        matches!(
            arc.shape,
            Shape::Arc {
                ccw: false,
                turns: 1,
                ..
            }
        ),
        "{:?}",
        arc.shape
    );
}

/// The next operation starts from the angle the last one ended at, so its links turn from
/// there, whatever the turn count.
#[test]
fn linking_starts_from_the_angle_of_its_start() {
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 30.0, 9.0)]);
    let from = hinted(radial(0.0, SAFE_R, 0.0), 720.0);
    let l = link_poses(&tp, &params(), &machine(), &from).unwrap();
    let mut p = program(l.items.clone());
    // The program's own start is at A 0: bring the joint to 720° first, as the operation
    // before would have.
    let wind = |deg: f64| {
        Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Arc {
                center: Vec3::ZERO,
                normal: UnitVec3::X,
                ccw: false,
                turns: 1,
            },
            to: radial(0.0, SAFE_R, 0.0),
            hint: vec![JointHint {
                joint: "A".into(),
                deg,
            }],
        })
    };
    p.blocks[0].items.insert(2, wind(720.0));
    p.blocks[0].items.insert(
        2,
        Item::Move(Move {
            kind: MoveKind::Rapid,
            shape: Shape::Line,
            to: radial(0.0, SAFE_R, 0.0),
            hint: vec![],
        }),
    );
    pathcraft_ir::validate_on_chain(&p, Pose::new(v(0.0, 0.0, 30.0), UnitVec3::Z), &machine())
        .unwrap();
    // The chain's hint says 0° (two turns back): the link unwinds them.
    let arc = moves(&l.items)[0];
    assert!(
        matches!(
            arc.shape,
            Shape::Arc {
                ccw: true,
                turns: 1,
                ..
            }
        ),
        "{:?}",
        arc.shape
    );
    // Without a hint on the chain the joint turns the least way from 720°.
    let mut tp = tp;
    for pt in &mut tp.chains[0].points {
        pt.hint.clear();
    }
    let l = link_poses(&tp, &params(), &machine(), &from).unwrap();
    assert!((l.end.hint[0].deg - 750.0).abs() < 1e-9, "{:?}", l.end.hint);
}

/// A tip off the line through the axis along the tool axis is brought across at the tangent
/// height with the axis standing still, after the arc.
#[test]
fn a_tip_beside_the_axis_crosses_at_the_tangent_height() {
    let off = |x: f64, y: f64, z: f64| point(Pose::new(v(x, y, z), UnitVec3::Z));
    let chain = PoseChain {
        points: vec![off(5.0, 3.0, 8.0), off(45.0, 3.0, 8.0)],
        bends: vec![],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    let l = link(&toolpath(vec![chain]));
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let ms = moves(&l.items);
    assert!((ms[1].to.p - v(5.0, 0.0, 20.0)).length() < 1e-12);
    assert!((ms[2].to.p - v(5.0, 3.0, 20.0)).length() < 1e-12);
    assert!(matches!(
        ms[3].kind,
        MoveKind::Feed {
            class: FeedClass::Plunge,
            ..
        }
    ));
    assert_rapids_clear(&l.items, start().pose);
}

/// Every chain move keeps its shape, its hint and its feed times its scale.
#[test]
fn chain_moves_keep_their_shapes_hints_and_scaled_feeds() {
    let mut g = groove(5.0, 0.0, 45.0, 90.0, 9.0);
    g.feed_scale = vec![0.5];
    let l = link(&toolpath(vec![g.clone()]));
    let cut = moves(&l.items)[3];
    assert_eq!(
        cut.kind,
        MoveKind::Feed {
            f: 200.0,
            class: FeedClass::Cut
        }
    );
    assert_eq!(cut.to, g.points[1].pose);
    assert_eq!(cut.hint, g.points[1].hint);
    assert!(matches!(
        cut.shape,
        Shape::Arc {
            turns: 0,
            ccw: false,
            ..
        }
    ));
}

#[test]
fn what_pose_chains_cannot_take_is_an_error_naming_it() {
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 90.0, 9.0)]);
    let err = |p: &PoseLinkParams, kin: &KinChain, tp: &PoseToolpath| {
        link_poses(tp, p, kin, &start()).unwrap_err()
    };
    // A ramp or a helix entry.
    for entry in [
        Entry::Ramp { angle: 5.0 },
        Entry::Helix {
            r: 1.0,
            angle: 5.0,
            or_plunge: false,
        },
    ] {
        let mut p = params();
        p.linking.entry = entry;
        let e = err(&p, &machine(), &tp);
        assert_eq!(e.code, code::UNSUPPORTED);
        assert!(e.pointer.ends_with("/linking/entry"), "{}", e.pointer);
    }
    // A tool that cannot plunge.
    let mut p = params();
    p.ramp_limit = 10.0;
    let e = err(&p, &machine(), &tp);
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("cannot plunge"));
    // Lead arcs are not chorded; line leads need a wrapped operation's unrolled plane and
    // the room the chain reports.
    let mut p = params();
    p.wrap_radius = Some(9.0);
    p.linking.lead_in = Some(Lead::Arc { r: 2.0 });
    let e = err(&p, &machine(), &tp);
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.pointer.ends_with("/linking/lead_in/arc"), "{}", e.pointer);
    let mut p = params();
    p.linking.lead_out = Some(Lead::Line { length: 2.0 });
    let e = err(&p, &machine(), &tp);
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(
        e.pointer.ends_with("/linking/lead_out/line/length"),
        "{}",
        e.pointer
    );
    p.wrap_radius = Some(9.0);
    let e = err(&p, &machine(), &tp);
    assert_eq!(e.code, code::INVALID_VALUE);
    assert!(e.message.contains("room for 0.000 mm"), "{}", e.message);
    for r in [0.0, -9.0, f64::NAN] {
        p.wrap_radius = Some(r);
        let mut room = tp.clone();
        room.chains[0].line_room = [5.0; 2];
        let e = err(&p, &machine(), &room);
        assert!(e.message.contains("wrap radius"), "{}", e.message);
    }
    // A safe_r that is not a radius.
    for r in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let mut p = params();
        p.safe_r = r;
        let e = err(&p, &machine(), &tp);
        assert_eq!(e.code, code::INVALID_VALUE);
        assert_eq!(e.pointer, p.clearance_pointer);
    }
    // A machine without a rotary joint.
    let linear = JointKind::Linear { limits: None };
    let xyz = KinChain::new(
        vec![
            joint("X", UnitVec3::X, linear, 5000.0),
            joint("Y", UnitVec3::Y, linear, 5000.0),
            joint("Z", UnitVec3::Z, linear, 1000.0),
        ],
        &[],
        &["X", "Y", "Z"],
    )
    .unwrap();
    let e = err(&params(), &xyz, &tp);
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
    // A chain the machine cannot reach (a tool axis along the joint's line).
    let along = PoseChain {
        points: vec![
            point(Pose::new(v(5.0, 0.0, 9.0), UnitVec3::X)),
            point(Pose::new(v(9.0, 0.0, 9.0), UnitVec3::X)),
        ],
        bends: vec![],
        feed_scale: vec![],
        group: 0,
        ..Default::default()
    };
    let e = err(&params(), &machine(), &toolpath(vec![along]));
    assert_eq!(e.code, code::INVALID_VALUE);
    // A start whose tool axis has no tangent height.
    let from = point(Pose::new(v(0.0, 0.0, 30.0), UnitVec3::X));
    let e = link_poses(&tp, &params(), &machine(), &from).unwrap_err();
    assert!(
        e.code == code::UNSUPPORTED_AXIS_MODE || e.code == code::INVALID_VALUE,
        "{e:?}"
    );
}

/// An empty toolpath only brings the tool onto the cylinder.
#[test]
fn no_chains_link_to_the_cylinder_only() {
    let l = link(&toolpath(vec![]));
    assert_eq!(moves(&l.items).len(), 1);
    assert!((l.end.pose.p - v(0.0, 0.0, 20.0)).length() < 1e-12);
}

fn limits() -> FeedLimits {
    FeedLimits {
        axes: vec![
            ("X".into(), UnitVec3::X.get(), 5000.0),
            ("Y".into(), UnitVec3::Y.get(), 5000.0),
            ("Z".into(), UnitVec3::Z.get(), 1000.0),
        ],
        max_plunge: 100.0,
        max_cut: 4000.0,
        feed_steps: 10.0,
    }
}

/// A turning cut faster than A's 3600 deg/min runs at A's limit, unrounded (inverse time); the
/// plunge is held to max_plunge in steps of the feed resolution; the rest keep their feeds.
#[test]
fn feeds_are_lowered_to_the_joints_rates() {
    let mut p = params();
    p.feeds.cut = 3000.0;
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 90.0, 9.0)]);
    let mut l = link_poses(&tp, &p, &machine(), &start()).unwrap();
    let lim = limit_pose_feeds(&mut l.items, &start(), &machine(), &limits()).unwrap();
    assert_eq!(lim.moves, 2);
    assert!(lim.by.contains(&"A".to_owned()), "{:?}", lim.by);
    assert!(lim.by.contains(&"max_plunge".to_owned()), "{:?}", lim.by);
    let ms = moves(&l.items);
    assert_eq!(
        ms[2].kind,
        MoveKind::Feed {
            f: 100.0,
            class: FeedClass::Plunge
        }
    );
    // The helix: 90° at r 9 over 40 mm of X.
    let quarter = m::PI / 2.0;
    let length = ((quarter * 9.0) * (quarter * 9.0) + 1600.0).sqrt();
    // A turns 90° in length / f minutes: at most 3600 deg/min.
    let MoveKind::Feed { f, .. } = ms[3].kind else {
        panic!()
    };
    assert!((f - 3600.0 * length / 90.0).abs() < 1e-9, "{f}");
    assert!(90.0 / (length / f) <= 3600.0 * (1.0 + 1e-12));
    // Within the limits nothing changes.
    let mut l = link(&tp);
    let before = l.items.clone();
    let mut lim = limits();
    lim.max_plunge = 1000.0;
    let out = limit_pose_feeds(&mut l.items, &start(), &machine(), &lim).unwrap();
    assert_eq!(out, Limited::default());
    assert_eq!(l.items, before);
}

/// The linear axes together are held to max_cut on a turning move.
#[test]
fn a_turning_moves_linear_speed_is_held_to_max_cut() {
    let mut p = params();
    p.feeds.cut = 3000.0;
    // A long groove turning little: X carries almost the whole feed.
    let tp = toolpath(vec![groove(5.0, 0.0, 405.0, 1.0, 9.0)]);
    let mut l = link_poses(&tp, &p, &machine(), &start()).unwrap();
    let mut lim = limits();
    lim.max_cut = 1000.0;
    lim.max_plunge = 1000.0;
    let out = limit_pose_feeds(&mut l.items, &start(), &machine(), &lim).unwrap();
    assert_eq!(out.by, vec!["max_cut".to_owned()]);
    let MoveKind::Feed { f, .. } = moves(&l.items)[3].kind else {
        panic!()
    };
    // f · 400 / L of X per minute is max_cut.
    let a = m::PI / 180.0;
    let length = ((a * 9.0) * (a * 9.0) + 400.0 * 400.0).sqrt();
    assert!((f * 400.0 / length - 1000.0).abs() < 1e-9, "{f}");
}

/// A chain that reports the material above its entry is entered by a rapid down its tool axis
/// to the standoff above that material and a plunge from there; one that starts clear of the
/// material by a rapid alone, which a tool that cannot plunge may take.
#[test]
fn the_material_above_the_entry_stops_the_rapid_at_the_standoff() {
    let mut g = groove(5.0, 0.0, 45.0, 90.0, 9.0);
    g.material_above = Some(1.0);
    let l = link(&toolpath(vec![g.clone()]));
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let ms = moves(&l.items);
    assert_eq!(ms[2].kind, MoveKind::Rapid);
    assert!((ms[2].to.p - v(5.0, 0.0, 9.0 + 1.0 + crate::RAPID_STANDOFF)).length() < 1e-12);
    assert!(matches!(
        ms[3].kind,
        MoveKind::Feed {
            class: FeedClass::Plunge,
            ..
        }
    ));
    assert!((ms[3].to.p - v(5.0, 0.0, 9.0)).length() < 1e-12);
    assert_rapids_clear(&l.items, start().pose);
    // Clear of the material: straight down by rapid, for any tool.
    g.material_above = Some(-1.5);
    let mut p = params();
    p.ramp_limit = 10.0;
    let l = link_poses(&toolpath(vec![g.clone()]), &p, &machine(), &start()).unwrap();
    let ms = moves(&l.items);
    assert_eq!(ms[2].kind, MoveKind::Rapid);
    assert!((ms[2].to.p - v(5.0, 0.0, 9.0)).length() < 1e-12);
    assert!(matches!(
        ms[3].kind,
        MoveKind::Feed {
            class: FeedClass::Cut,
            ..
        }
    ));
    // Material within the standoff of the cylinder: an error at safe_r.
    g.material_above = Some(SAFE_R - 9.0 - 0.5);
    let e = link_poses(&toolpath(vec![g]), &params(), &machine(), &start()).unwrap_err();
    assert_eq!(e.pointer, params().clearance_pointer);
}

/// Line leads on the unrolled plane of a wrapped groove: the groove's straight line on the
/// plane carried on before and after it, so each lead is a helix about the axis at the
/// groove's radius, fed at the lead feed, and the program stays valid on the chain.
#[test]
fn line_leads_continue_the_groove_on_the_unrolled_plane() {
    let r_w = 9.0;
    let mut g = groove(5.0, 0.0, 25.0, 90.0, r_w);
    g.line_room = [3.0, 3.0];
    g.points[0].hint.clear();
    let mut p = params();
    p.wrap_radius = Some(r_w);
    p.feeds.lead = Some(250.0);
    p.linking.lead_in = Some(Lead::Line { length: 2.0 });
    p.linking.lead_out = Some(Lead::Line { length: 3.0 });
    let l = link_poses(&toolpath(vec![g]), &p, &machine(), &start()).unwrap();
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    assert_rapids_clear(&l.items, start().pose);
    // On the plane: 20 mm along X and 9·π/2 mm around.
    let (dx, ds) = (20.0, r_w * m::PI / 2.0);
    let len = (dx * dx + ds * ds).sqrt();
    let deg = |s: f64| s / r_w * 180.0 / m::PI;
    let ms = moves(&l.items);
    let lead_in = ms
        .iter()
        .position(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::LeadIn,
                    ..
                }
            )
        })
        .unwrap();
    // The plunge ends where the lead starts, 2 mm back on the plane.
    let start_at = radial(5.0 - 2.0 * dx / len, r_w, -deg(2.0 * ds / len));
    assert!((ms[lead_in - 1].to.p - start_at.p).length() < 1e-9);
    assert!(ms[lead_in - 1].to.axis.approx_eq(start_at.axis, 1e-12));
    let li = ms[lead_in];
    assert_eq!(
        li.kind,
        MoveKind::Feed {
            f: 250.0,
            class: FeedClass::LeadIn
        }
    );
    assert!(matches!(
        li.shape,
        Shape::Arc {
            ccw: false,
            turns: 0,
            ..
        }
    ));
    assert!((li.to.p - radial(5.0, r_w, 0.0).p).length() < 1e-9);
    let lo = ms[lead_in + 2];
    assert!(matches!(
        lo.kind,
        MoveKind::Feed {
            class: FeedClass::LeadOut,
            ..
        }
    ));
    let end_at = radial(25.0 + 3.0 * dx / len, r_w, 90.0 + deg(3.0 * ds / len));
    assert!((lo.to.p - end_at.p).length() < 1e-9);
    assert!((lo.hint[0].deg - (90.0 + deg(3.0 * ds / len))).abs() < 1e-9);
    // A lead along the axis alone turns nothing: a line.
    let mut along = PoseChain {
        points: vec![
            point(radial(5.0, r_w, 30.0)),
            point(radial(25.0, r_w, 30.0)),
        ],
        line_room: [3.0, 3.0],
        ..Default::default()
    };
    along.bends = vec![PoseBend::Straight];
    let l = link_poses(&toolpath(vec![along]), &p, &machine(), &start()).unwrap();
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let lead = moves(&l.items)
        .into_iter()
        .find(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::LeadIn,
                    ..
                }
            )
        })
        .unwrap();
    assert_eq!(lead.shape, Shape::Line);
}

/// The limit holds the move's average joint rates. A turning straight move between two radial
/// poses at one radius moves no linear joint across the axis on average, yet split into
/// parts along the tip's line, as the post may write it, its Z sinks to the chord's middle and
/// rises again: the parts run Z well past the average the limit saw. Holding each written
/// part is the post's (M7.11); this test pins the gap down so that it stays visible.
#[test]
fn a_turning_straight_moves_parts_run_the_joints_unevenly() {
    let chain = PoseChain {
        points: vec![
            point(radial(5.0, 12.0, 0.0)),
            point(radial(25.0, 12.0, 60.0)),
        ],
        bends: vec![PoseBend::Straight],
        ..Default::default()
    };
    let mut p = params();
    p.feeds.cut = 3000.0;
    let mut l = link_poses(&toolpath(vec![chain]), &p, &machine(), &start()).unwrap();
    let mut lim = limits();
    lim.max_plunge = 1000.0;
    limit_pose_feeds(&mut l.items, &start(), &machine(), &lim).unwrap();
    let ms = moves(&l.items);
    let cut = ms
        .iter()
        .position(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::Cut,
                    ..
                }
            )
        })
        .unwrap();
    let (a, b) = (ms[cut - 1].to, ms[cut].to);
    let MoveKind::Feed { f, .. } = ms[cut].kind else {
        panic!()
    };
    let length = (b.p - a.p).length();
    // On average A turns 60° in length / f minutes, its limit of 3600 deg/min, and Z stands.
    assert!((60.0 * f / length - 3600.0).abs() < 1e-6, "{f}");
    // The IR path: the tip on its line, the axis on its great circle.
    let (u0, u1) = (a.axis.get(), b.axis.get());
    let w = m::acos(u0.dot(u1));
    let pose = |s: f64| {
        let u = (u0 * m::sin((1.0 - s) * w) + u1 * m::sin(s * w)) * (1.0 / m::sin(w));
        Pose::new(a.p + (b.p - a.p) * s, UnitVec3::new(u).unwrap())
    };
    let kin = machine();
    let n = 8;
    let minutes = length / n as f64 / f;
    let mut q = pathcraft_kin::ik(&kin, a, &Joints(vec![0.0; 4]), &[]).unwrap();
    let (z0, mut fastest_z) = (q.0[2], 0.0f64);
    for k in 1..=n {
        let next = pathcraft_kin::ik(&kin, pose(k as f64 / n as f64), &q, &[]).unwrap();
        fastest_z = fastest_z.max((next.0[2] - q.0[2]).abs() / minutes);
        q = next;
    }
    assert!((q.0[2] - z0).abs() < 1e-9);
    // The chord's middle stands 12·(1 − cos 30°) ≈ 1.6 mm lower: its first part alone moves Z
    // at hundreds of mm/min.
    assert!(fastest_z > 100.0, "{fastest_z}");
}

/// The material is measured over the chain's first point, so with a lead-in (whose start
/// nobody measured) the entry plunges from the cylinder, whatever the chain reports.
#[test]
fn a_lead_ins_entry_plunges_from_the_cylinder() {
    let mut g = groove(5.0, 0.0, 25.0, 90.0, 9.0);
    g.line_room = [3.0, 0.0];
    g.material_above = Some(-4.0);
    let mut p = params();
    p.wrap_radius = Some(9.0);
    p.linking.lead_in = Some(Lead::Line { length: 2.0 });
    let l = link_poses(&toolpath(vec![g]), &p, &machine(), &start()).unwrap();
    let ms = moves(&l.items);
    let i = ms
        .iter()
        .position(|mv| matches!(mv.kind, MoveKind::Feed { .. }))
        .unwrap();
    assert!(matches!(
        ms[i].kind,
        MoveKind::Feed {
            class: FeedClass::Plunge,
            ..
        }
    ));
    let from = ms[i - 1].to;
    assert!(
        (from.p.dot(from.axis.get()) - SAFE_R).abs() < 1e-9,
        "{from:?}"
    );
    // A tool that cannot plunge cannot take that entry either.
    p.ramp_limit = 10.0;
    let mut g = groove(5.0, 0.0, 25.0, 90.0, 9.0);
    g.line_room = [3.0, 0.0];
    g.material_above = Some(-4.0);
    let e = link_poses(&toolpath(vec![g]), &p, &machine(), &start()).unwrap_err();
    assert!(e.message.contains("cannot plunge"), "{}", e.message);
}

// Chains whose tool axis misses the joint's axis (architecture §12.1, "Policies"): the
// `offset`, `lean` and `accessible` policies' poses, linked as M7.12 links any pose chain.

/// The pose at `x` and A = `deg` whose tool axis passes the X axis at `d` (machine Y) with the
/// tip `h` along it (machine Z): the tip lies `√(d² + h²)` from the axis.
fn beside(x: f64, d: f64, h: f64, deg: f64) -> Pose {
    let (s, c) = m::sin_cos_deg(deg);
    // Machine +Y at A = `deg` in the workpiece frame: across the joint and the tool axis.
    let across = v(0.0, c, -s);
    let axis = v(0.0, s, c);
    Pose::new(
        v(x, 0.0, 0.0) + across * d + axis * h,
        UnitVec3::new(axis).unwrap(),
    )
}

/// An `offset` pass at one height: one helix about the X axis from (x0, a0) to (x1, a1).
fn offset_pass(x0: f64, a0: f64, x1: f64, a1: f64, d: f64, h: f64) -> PoseChain {
    PoseChain {
        points: vec![
            hinted(beside(x0, d, h, a0), a0),
            hinted(beside(x1, d, h, a1), a1),
        ],
        bends: vec![PoseBend::Arc {
            center: Vec3::ZERO,
            normal: UnitVec3::X,
            ccw: a1 < a0,
        }],
        group: 0,
        ..Default::default()
    }
}

/// Machine Y at every move's end, through the chain's `ik` along the program.
fn machine_y(items: &[Item]) -> Vec<f64> {
    let kin = machine();
    let mut q = Joints(vec![0.0, 0.0, 30.0, 0.0]);
    moves(items)
        .into_iter()
        .map(|mv| {
            let hints: Vec<(usize, f64)> =
                mv.hint.iter().map(|h| (3, h.deg.to_radians())).collect();
            q = pathcraft_kin::ik(&kin, mv.to, &q, &hints)
                .or_else(|_| pathcraft_kin::ik(&kin, mv.to, &q, &[]))
                .unwrap();
            q.0[1]
        })
        .collect()
}

/// Two `offset` passes on either side of the axis: each entered down its own tool axis from the
/// tangent height, where the tip is brought across to the pass's offset with the axis
/// standing still; between them the link turns the joint on the cylinder with the tip at the
/// tangent height; the program is valid on the chain and keeps the rapid policy, and machine Y
/// is the offset of each pass while it cuts and the first one's on the turn between them.
#[test]
fn offset_passes_on_both_sides_of_the_axis_are_linked_on_the_cylinder() {
    let tp = toolpath(vec![
        offset_pass(5.0, 0.0, 25.0, 90.0, 4.0, 6.0),
        offset_pass(30.0, 200.0, 10.0, 250.0, -9.0, 3.0),
    ]);
    let l = link(&tp);
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    let ms = moves(&l.items);
    // On the cylinder: along X to above the first entry, across to its offset, the turn to
    // the second pass, and across to that one's offset.
    assert_eq!(assert_rapids_clear(&l.items, start().pose), 4);
    let ys = machine_y(&l.items);
    let mut plunges = 0;
    for (k, mv) in ms.iter().enumerate() {
        match mv.kind {
            MoveKind::Feed {
                class: FeedClass::Plunge,
                ..
            } => {
                // Down the tool axis from the tangent height, beside the axis by the offset.
                let from = ms[k - 1].to;
                let u = mv.to.axis.get();
                assert!(from.axis.approx_eq(mv.to.axis, 1e-12));
                let dp = from.p - mv.to.p;
                assert!((dp - u * dp.dot(u)).length() < 1e-9);
                assert!((from.p.dot(u) - SAFE_R).abs() < 1e-9);
                let d = [4.0, -9.0][plunges];
                assert!(
                    (ys[k - 1] - d).abs() < 1e-9 && (ys[k] - d).abs() < 1e-9,
                    "{ys:?}"
                );
                plunges += 1;
            }
            MoveKind::Feed {
                class: FeedClass::Cut,
                ..
            } => {
                let d = [4.0, -9.0][plunges - 1];
                assert!((ys[k] - d).abs() < 1e-9, "{ys:?}");
                assert!(matches!(mv.shape, Shape::Arc { .. }));
            }
            // The turn keeps the tip's distance from the axis, so the first pass's offset.
            MoveKind::Rapid if matches!(mv.shape, Shape::Arc { .. }) => {
                assert!((ys[k] - 4.0).abs() < 1e-9, "{ys:?}");
            }
            _ => {}
        }
    }
    assert_eq!(plunges, 2);
    // The joint ends at the second pass's angle, which the link reached by the least turn.
    assert!((l.end.hint[0].deg - 250.0).abs() < 1e-9);
}

/// A leaned chain with the material above its entry: the rapid stops at the standoff above that
/// material along the leaned tool axis, and the plunge follows that axis to the entry, the tip
/// beside the line through the axis along it.
#[test]
fn a_leaned_entry_runs_down_its_own_tool_axis_to_the_standoff() {
    let (s, c) = m::sin_cos_deg(35.0);
    let r = 8.0;
    let mut chain = PoseChain {
        points: vec![
            point(beside(5.0, r * s, r * c, 20.0)),
            point(beside(15.0, r * s, r * c, 20.0)),
        ],
        bends: vec![PoseBend::Straight],
        group: 0,
        ..Default::default()
    };
    chain.material_above = Some(1.5);
    let l = link(&toolpath(vec![chain.clone()]));
    pathcraft_ir::validate_on_chain(&program(l.items.clone()), start().pose, &machine()).unwrap();
    assert_rapids_clear(&l.items, start().pose);
    let ms = moves(&l.items);
    let entry = chain.points[0].pose;
    let u = entry.axis.get();
    let k = ms
        .iter()
        .position(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::Plunge,
                    ..
                }
            )
        })
        .unwrap();
    assert_eq!(ms[k - 1].kind, MoveKind::Rapid);
    let standoff = entry.p + u * (1.5 + crate::RAPID_STANDOFF);
    assert!(
        (ms[k - 1].to.p - standoff).length() < 1e-9,
        "{}",
        ms[k - 1].to.p
    );
    assert!((ms[k].to.p - entry.p).length() < 1e-12);
    // The tip is beside the axis: its tool line passes the axis at r·sin 35°.
    let tip = v(0.0, ms[k].to.p.y, ms[k].to.p.z);
    let foot = tip - u * tip.dot(u);
    assert!((foot.length() - r * s).abs() < 1e-9);
    let ys = machine_y(&l.items);
    assert!(
        (ys[k] - r * s).abs() < 1e-9 && (ys[k - 1] - r * s).abs() < 1e-9,
        "{ys:?}"
    );
}

/// Feeds beside the axis. An `offset` helix runs at A's limit over the tip's own helix,
/// `√((ρ·Δa)² + Δx²)` with ρ = √(d² + h²). A lean changed along a short tip path moves the linear
/// axes much further than the tip, so `max_cut` lowers an ordinary feed (`feed_limited`).
#[test]
fn feeds_beside_the_axis_are_lowered_by_the_tips_own_path() {
    let mut p = params();
    p.feeds.cut = 3000.0;
    let mut lim = limits();
    lim.max_plunge = 1000.0;
    let (d, h) = (6.0, 8.0);
    let tp = toolpath(vec![offset_pass(5.0, 0.0, 45.0, 90.0, d, h)]);
    let mut l = link_poses(&tp, &p, &machine(), &start()).unwrap();
    let out = limit_pose_feeds(&mut l.items, &start(), &machine(), &lim).unwrap();
    assert_eq!(out.by, vec!["A".to_owned()]);
    let ms = moves(&l.items);
    let cut = ms
        .iter()
        .find(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::Cut,
                    ..
                }
            )
        })
        .unwrap();
    let MoveKind::Feed { f, .. } = cut.kind else {
        panic!()
    };
    let quarter = m::PI / 2.0;
    let arc = quarter * (d * d + h * h).sqrt();
    let length = (arc * arc + 1600.0).sqrt();
    assert!((f - 3600.0 * length / 90.0).abs() < 1e-9, "{f}");
    // The lean from 0 to 20° at 20 mm while the tip moves 1 mm along X.
    let chain = PoseChain {
        points: vec![
            point(beside(5.0, 0.0, 20.0, 0.0)),
            point(beside(
                6.0,
                -20.0 * m::sin_cos_deg(20.0).0,
                20.0 * m::sin_cos_deg(20.0).1,
                20.0,
            )),
        ],
        bends: vec![PoseBend::Straight],
        group: 0,
        ..Default::default()
    };
    assert!((chain.points[1].pose.p - chain.points[0].pose.p - v(1.0, 0.0, 0.0)).length() < 1e-9);
    let mut l = link_poses(&toolpath(vec![chain]), &p, &machine(), &start()).unwrap();
    lim.max_cut = 1000.0;
    let out = limit_pose_feeds(&mut l.items, &start(), &machine(), &lim).unwrap();
    assert!(out.by.contains(&"max_cut".to_owned()), "{:?}", out.by);
    let ms = moves(&l.items);
    let k = ms
        .iter()
        .position(|mv| {
            matches!(
                mv.kind,
                MoveKind::Feed {
                    class: FeedClass::Cut,
                    ..
                }
            )
        })
        .unwrap();
    let MoveKind::Feed { f, .. } = ms[k].kind else {
        panic!()
    };
    // X, Y and Z travel about 7 mm for the tip's 1 mm: f · 7 / 1 of them per minute is max_cut,
    // far below A's limit of 3600°/min · 1 mm / 20° = 180 mm/min.
    let kin = machine();
    let a = pathcraft_kin::ik(&kin, ms[k - 1].to, &Joints(vec![0.0; 4]), &[]).unwrap();
    let b = pathcraft_kin::ik(&kin, ms[k].to, &a, &[]).unwrap();
    let linear = (0..3)
        .map(|i| (b.0[i] - a.0[i]) * (b.0[i] - a.0[i]))
        .sum::<f64>()
        .sqrt();
    assert!(linear > 6.0, "{linear}");
    assert!(
        (f * linear / 1.0 - 1000.0).abs() < 1e-6,
        "{f} over {linear}"
    );
    assert!(f < 180.0);
}

/// A laser's pose chain is refused by name, never linked as a cutter's, which would drop its
/// beam power.
#[test]
fn a_lasers_pose_chain_is_refused_not_linked_as_a_cutters() {
    let mut laser = groove(5.0, 0.0, 45.0, 90.0, 9.0);
    laser.power = vec![0.4];
    let tp = toolpath(vec![groove(5.0, 0.0, 45.0, 90.0, 9.0), laser]);
    let e = link_poses(&tp, &params(), &machine(), &start()).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, params().op_pointer);
    assert!(
        e.message.starts_with("chain 1 is a laser's") && e.message.contains("M7.18"),
        "{e}"
    );
}

/// A beam's feed on a turning move is never lowered: `limit_pose_feeds` leaves it, and
/// `pose_beam_over_limit` finds the first one above a limit, a joint's rate included, for the
/// caller's error (architecture §3, "Laser operations"; M7.18).
#[test]
fn a_beams_feed_above_a_limit_is_found_never_lowered() {
    let at = hinted(radial(5.0, 9.0, 0.0), 0.0);
    let beam = |f: f64, to: Pose, shape: Shape| {
        Item::Move(Move {
            kind: MoveKind::Beam { f, power: 0.5 },
            shape,
            to,
            hint: vec![],
        })
    };
    let helix = Shape::Arc {
        center: Vec3::ZERO,
        normal: UnitVec3::X,
        ccw: false,
        turns: 0,
    };
    let end = radial(45.0, 9.0, 90.0);
    // 90° of A over √((9·π/2)² + 40²) mm: A's 3600°/min allows 1729 mm/min.
    let quarter = m::PI / 2.0;
    let length = ((quarter * 9.0) * (quarter * 9.0) + 1600.0).sqrt();
    let most = 3600.0 * length / 90.0;
    let mut items = vec![beam(3000.0, end, helix)];
    let before = items.clone();
    let out = limit_pose_feeds(&mut items, &at, &machine(), &limits()).unwrap();
    assert_eq!(out, Limited::default());
    assert_eq!(items, before);
    let (p, f, allowed, by) = pose_beam_over_limit(&items, &at, &machine(), &limits())
        .unwrap()
        .unwrap();
    assert!((p - end.p).length() < 1e-12);
    assert_eq!((f, by.as_str()), (3000.0, "A"));
    assert!((allowed - most).abs() < 1e-6, "{allowed} vs {most}");
    // At A's limit or below, nothing is found.
    let slow = vec![beam(most * 0.999, end, helix)];
    assert_eq!(
        pose_beam_over_limit(&slow, &at, &machine(), &limits()).unwrap(),
        None
    );
    // A move that turns no joint is held to max_cut (4000 mm/min).
    let along = vec![beam(4500.0, radial(45.0, 9.0, 0.0), Shape::Line)];
    let (_, _, allowed, by) = pose_beam_over_limit(&along, &at, &machine(), &limits())
        .unwrap()
        .unwrap();
    assert_eq!((allowed, by.as_str()), (4000.0, "max_cut"));
}
