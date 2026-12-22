//! `retract: minimum` and the keep-down rapids of a setup that uses it (M2h.16, D121).

use super::*;
use crate::LinkParams;
use crate::link;
use crate::link_keep_down;
use pathcraft_geom::Pose;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_job::Feeds;
use pathcraft_job::Linking;
use pathcraft_job::Retract;
use pathcraft_strategy::Bend;
use pathcraft_strategy::Severity;
use pathcraft_strategy::material::InProcess;
use pathcraft_tool::Cutter;
use std::sync::Arc;

const OP: &str = "/setups/0/operations/1";
const C: f64 = 1.0;
/// The heightfield's cells and tolerance.
const CELL: f64 = 0.5;
const TOL: f64 = 0.02;

fn tool(cutter: Cutter) -> Tool {
    Tool {
        number: 1,
        name: "t".into(),
        shank_d: cutter.diameter(),
        cutter,
        measured_d: None,
        flute_length: 20.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn flat(d: f64) -> Tool {
    tool(Cutter::Flat { d })
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn chain(points: Vec<Vec3>, material_top: f64) -> Chain {
    Chain {
        bends: vec![Bend::Straight; points.len().saturating_sub(1)],
        points,
        material_top,
        enters_material: true,
        dwell: None,
        group: 0,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0; 2],
        line_room: [0.0; 2],
        feed_scale: Vec::new(),
        power: Vec::new(),
    }
}

fn toolpath(chains: Vec<Chain>) -> Toolpath {
    Toolpath {
        axis: UnitVec3::Z,
        chains,
        reorder: false,
        links: Vec::new(),
    }
}

/// Stock 100 × 100 from z = −20 to the top at 0.
fn stock() -> Aabb3 {
    Aabb3 {
        min: v(0.0, 0.0, -20.0),
        max: v(100.0, 100.0, 0.0),
    }
}

/// An earlier operation's cut with `tool` along `chains`.
fn earlier(tool: Tool, chains: Vec<Chain>) -> Arc<Cut> {
    Arc::new(Cut {
        op_pointer: "/setups/0/operations/0".into(),
        tool,
        toolpath: toolpath(chains),
    })
}

fn rapids(cuts: Vec<Arc<Cut>>, fixtures: Vec<KeepDownFixture>) -> KeepDownRapids {
    let field = InProcess::new(OP, stock(), cuts.clone())
        .heightfield_bounded(UnitVec3::Z, CELL, TOL)
        .unwrap();
    KeepDownRapids {
        clearance: C,
        stock: stock(),
        material: Some(field),
        fixtures,
        setup_pointer: "/setups/0".into(),
        cancel: Cancel::never(),
        stopped: None,
        hold_end: false,
    }
}

fn params(retract: Retract, safe_z: f64) -> LinkParams {
    LinkParams {
        op_pointer: OP.into(),
        clearance_pointer: "/setups/0/clearance/plane/safe_z".into(),
        safe_z,
        feeds: Feeds {
            rpm: 10000.0,
            cut: 1000.0,
            plunge: 300.0,
            ramp: None,
            lead: None,
        },
        linking: Linking {
            retract,
            ..Linking::default()
        },
        ramp_limit: 90.0,
        tool_radius: 3.0,
    }
}

fn start(safe_z: f64) -> Pose {
    Pose::new(v(0.0, 0.0, safe_z), UnitVec3::Z)
}

/// The rapids of `items`, from `from`: each as its start and end.
fn rapid_moves(items: &[Item], from: Vec3) -> Vec<(Vec3, Vec3)> {
    let mut at = from;
    let mut out = Vec::new();
    for i in items {
        if let Item::Move(m) = i {
            if m.kind == MoveKind::Rapid {
                out.push((at, m.to.p));
            }
            at = m.to.p;
        }
    }
    out
}

/// Every rapid below safe_z (5) moves along one axis only (the strict policy's shape, a
/// traverse at safe_z may move along both), and none comes within `C` of the
/// material: a fine heightfield (cells of 0.1 mm) of `cuts`, then the linked chains, cut one at
/// a time in the order linking met them, holds no top within the dog-leg box grown by the reach
/// and `C` higher than the rapid's lower end less `C`. A rapid straight up is not judged: it
/// leaves where the cut left the tool (oracle.md §2 step 3).
fn assert_clear(items: &[Item], from: Vec3, cuts: Vec<Arc<Cut>>, tool: &Tool, op_chains: &[Chain]) {
    let mut fine = InProcess::new(OP, stock(), cuts)
        .heightfield(UnitVec3::Z, 0.1, 0.005)
        .unwrap();
    let reach = super::body(tool).parts.first().unwrap().radius + C;
    let mut chain_k = 0;
    let mut at = from;
    for i in items {
        let Item::Move(m) = i else { continue };
        let to = m.to.p;
        if m.kind == MoveKind::Rapid {
            let along = to.x == at.x && to.y == at.y;
            let level = to.z == at.z && (to.x == at.x || to.y == at.y || to.z >= 5.0);
            assert!(
                along || level,
                "rapid {at} -> {to} moves in two axes at once"
            );
            let up = along && to.z > at.z;
            if !up {
                let low = at.z.min(to.z);
                let (nx, ny) = fine.dims();
                for j in 0..ny {
                    for i in 0..nx {
                        let p = fine.centre(i, j).unwrap();
                        let inside = p.x >= at.x.min(to.x) - reach
                            && p.x <= at.x.max(to.x) + reach
                            && p.y >= at.y.min(to.y) - reach
                            && p.y <= at.y.max(to.y) + reach;
                        if inside {
                            let t = fine.top(i, j).unwrap();
                            assert!(
                                t <= low - C,
                                "rapid {at} -> {to}: material at {p} stands at {t}, within {C} mm"
                            );
                        }
                    }
                }
            }
        } else if let Some(c) = op_chains.get(chain_k)
            && c.points.last() == Some(&to)
        {
            // The chain's last move: the material loses it before the next rapid.
            fine.cut(&Cut {
                op_pointer: OP.into(),
                tool: tool.clone(),
                toolpath: toolpath(vec![c.clone()]),
            })
            .unwrap();
            chain_k += 1;
        }
        at = to;
    }
    assert_eq!(chain_k, op_chains.len(), "every chain was cut");
}

fn info(l: &crate::Linked) -> &str {
    l.diagnostics
        .iter()
        .find(|d| d.code == MINIMUM_RETRACTS)
        .map(|d| {
            assert_eq!(d.severity, Severity::Info);
            assert_eq!(d.pointer, format!("{OP}/linking/retract"));
            d.message.as_str()
        })
        .unwrap_or("")
}

/// Between two cuts on the floor of an earlier wide channel, the tool rises only to the
/// channel's floor plus the clearance and the margin, crosses there and descends; the info
/// counts the lift. Under `full` it goes to safe_z.
#[test]
fn minimum_lifts_to_the_material_in_between_plus_the_clearance() {
    let channel = earlier(
        flat(30.0),
        vec![chain(vec![v(5.0, 50.0, -10.0), v(95.0, 50.0, -10.0)], 0.0)],
    );
    let mine = vec![
        chain(vec![v(20.0, 50.0, -10.0), v(40.0, 50.0, -10.0)], -10.0),
        chain(vec![v(60.0, 50.0, -10.0), v(80.0, 50.0, -10.0)], -10.0),
    ];
    let t = flat(6.0);
    let mut k = rapids(vec![Arc::clone(&channel)], vec![]);
    let linked = link_keep_down(
        &toolpath(mine.clone()),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &t,
    )
    .unwrap();
    let h = -10.0 + C + MARGIN + TOL;
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 5.0));
    // In: across at safe_z and down to 1 mm above the start... then up, across, down.
    assert!(
        r.contains(&(v(40.0, 50.0, -10.0), v(40.0, 50.0, h))),
        "{r:?}"
    );
    assert!(r.contains(&(v(40.0, 50.0, h), v(60.0, 50.0, h))), "{r:?}");
    assert!(
        r.iter().all(|(a, b)| a.z.max(b.z) <= 5.0),
        "nothing above safe_z"
    );
    assert_eq!(
        info(&linked),
        "minimum: the tool lifts below safe_z between 1 of 1 pairs of cuts"
    );
    assert_clear(&linked.items, v(0.0, 0.0, 5.0), vec![channel], &t, &mine);
    // The material followed both chains.
    assert_eq!(k.stopped, None);
    // `full` in the same setup: up to safe_z between them.
    let mut k = rapids(vec![earlier(flat(30.0), vec![])], vec![]);
    let full = link_keep_down(
        &toolpath(mine),
        &params(Retract::Full, 5.0),
        start(5.0),
        &mut k,
        &t,
    )
    .unwrap();
    let r = rapid_moves(&full.items, v(0.0, 0.0, 5.0));
    assert!(
        r.contains(&(v(40.0, 50.0, -10.0), v(40.0, 50.0, 5.0))),
        "{r:?}"
    );
    assert_eq!(info(&full), "");
}

/// The operation's own cuts count: a raster pocket's chain lowers the material, so the lift to
/// the next cut inside it stays below the stock's top, where the material before the operation
/// alone would lift over it.
#[test]
fn the_next_lift_sees_the_cuts_the_operation_made() {
    // Passes from y = 15 to 45, 3 mm apart, x from 10 to 90, then to (50, 30).
    let mut pts = Vec::new();
    for (n, y) in (0..=10).map(|n| (n, 15.0 + 3.0 * n as f64)) {
        let (a, b) = if n % 2 == 0 {
            (10.0, 90.0)
        } else {
            (90.0, 10.0)
        };
        pts.push(v(a, y, -5.0));
        pts.push(v(b, y, -5.0));
    }
    pts.push(v(50.0, 30.0, -5.0));
    let mine = vec![
        chain(pts, 0.0),
        chain(vec![v(60.0, 30.0, -5.0), v(70.0, 30.0, -5.0)], -5.0),
    ];
    let t = flat(6.0);
    let mut k = rapids(vec![], vec![]);
    let linked = link_keep_down(
        &toolpath(mine.clone()),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &t,
    )
    .unwrap();
    let h = -5.0 + C + MARGIN + TOL;
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 5.0));
    assert!(r.contains(&(v(50.0, 30.0, h), v(60.0, 30.0, h))), "{r:?}");
    assert_clear(&linked.items, v(0.0, 0.0, 5.0), vec![], &t, &mine);
}

/// A diagonal lift crosses along one axis and then the other, choosing the order whose strips
/// lie lower: through an L-shaped channel, not over the corner of stock between its arms.
#[test]
fn a_diagonal_lift_takes_the_lower_of_its_two_l_shapes() {
    let l_channel = earlier(
        flat(20.0),
        vec![
            chain(vec![v(20.0, 20.0, -10.0), v(80.0, 20.0, -10.0)], 0.0),
            chain(vec![v(20.0, 20.0, -10.0), v(20.0, 80.0, -10.0)], 0.0),
        ],
    );
    let mine = vec![
        chain(vec![v(60.0, 20.0, -10.0), v(70.0, 20.0, -10.0)], -10.0),
        chain(vec![v(20.0, 70.0, -10.0), v(20.0, 60.0, -10.0)], -10.0),
    ];
    let t = flat(6.0);
    let mut k = rapids(vec![Arc::clone(&l_channel)], vec![]);
    let linked = link_keep_down(
        &toolpath(mine.clone()),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &t,
    )
    .unwrap();
    let h = -10.0 + C + MARGIN + TOL;
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 5.0));
    assert!(
        r.contains(&(v(70.0, 20.0, -10.0), v(70.0, 20.0, h))),
        "{r:?}"
    );
    assert!(r.contains(&(v(70.0, 20.0, h), v(20.0, 20.0, h))), "{r:?}");
    assert!(r.contains(&(v(20.0, 20.0, h), v(20.0, 70.0, h))), "{r:?}");
    assert_clear(&linked.items, v(0.0, 0.0, 5.0), vec![l_channel], &t, &mine);
}

/// A fixture between two cuts lifts the tool over its top plus the clearance and the margin.
#[test]
fn a_fixture_in_between_lifts_the_tool_over_it() {
    let clamp = KeepDownFixture {
        name: "the fixture `clamp`".into(),
        bbox: Aabb3 {
            min: v(45.0, 0.0, -20.0),
            max: v(55.0, 100.0, 2.0),
        },
    };
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0),
    ];
    let mut k = rapids(vec![], vec![clamp]);
    let linked = link_keep_down(
        &toolpath(mine),
        &params(Retract::Minimum, 7.0),
        start(7.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap();
    let h = 2.0 + C + MARGIN + TOL;
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 7.0));
    assert!(r.contains(&(v(30.0, 50.0, h), v(70.0, 50.0, h))), "{r:?}");
}

/// D121, Q2 (b): in a keep-down setup a `full` operation's descent stops clear of the walls
/// within its reach plus the clearance, not 1 mm over its own start: at the bottom of a slot
/// of the tool's width it stops above the slot's rim. Linked alone (strict policy) it stops 1 mm
/// over the start as before.
#[test]
fn a_descent_in_a_keep_down_setup_stops_clear_of_the_walls() {
    let slot = earlier(
        flat(6.0),
        vec![chain(vec![v(10.0, 50.0, -10.0), v(90.0, 50.0, -10.0)], 0.0)],
    );
    let mine = vec![chain(
        vec![v(50.0, 50.0, -10.0), v(60.0, 50.0, -10.0)],
        -10.0,
    )];
    let mut k = rapids(vec![slot], vec![]);
    let kept = link_keep_down(
        &toolpath(mine.clone()),
        &params(Retract::Full, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap();
    let r = rapid_moves(&kept.items, v(0.0, 0.0, 5.0));
    let rim = 0.0 + C + MARGIN + TOL;
    assert!(
        r.contains(&(v(50.0, 50.0, 5.0), v(50.0, 50.0, rim))),
        "{r:?}"
    );
    let alone = link(&toolpath(mine), &params(Retract::Full, 5.0), start(5.0)).unwrap();
    let r = rapid_moves(&alone.items, v(0.0, 0.0, 5.0));
    assert!(
        r.contains(&(v(50.0, 50.0, 5.0), v(50.0, 50.0, -9.0))),
        "{r:?}"
    );
}

/// A drill's pecks in a keep-down setup: every peck after the first descends to above the
/// hole's rim, not to 1 mm over the last peck's depth (the rim lies within the drill's reach
/// plus the clearance), and feeds down from there.
#[test]
fn a_pecks_descent_stops_above_the_holes_rim() {
    // Drilling plunges a flat end mill (`strategy::drill`).
    let drill = flat(6.0);
    let pecks = vec![
        chain(vec![v(50.0, 50.0, -2.0)], 1.0),
        chain(vec![v(50.0, 50.0, -4.0)], -2.0),
        chain(vec![v(50.0, 50.0, -6.0)], -4.0),
    ];
    let mut k = rapids(vec![], vec![]);
    let kept = link_keep_down(
        &toolpath(pecks.clone()),
        &params(Retract::Full, 5.0),
        start(5.0),
        &mut k,
        &drill,
    )
    .unwrap();
    let r = rapid_moves(&kept.items, v(0.0, 0.0, 5.0));
    let rim = 0.0 + C + MARGIN + TOL;
    let downs: Vec<f64> = r
        .iter()
        .filter(|(a, b)| b.z < a.z)
        .map(|(_, b)| b.z)
        .collect();
    // The first stops at the R plane (2 mm, above the rim's need); the later ones at the rim.
    assert_eq!(downs, vec![2.0, rim, rim]);
    // Alone: 1 mm over the last peck's depth.
    let alone = link(&toolpath(pecks), &params(Retract::Full, 5.0), start(5.0)).unwrap();
    let downs: Vec<f64> = rapid_moves(&alone.items, v(0.0, 0.0, 5.0))
        .iter()
        .filter(|(a, b)| b.z < a.z)
        .map(|(_, b)| b.z)
        .collect();
    assert_eq!(downs, vec![2.0, -1.0, -3.0]);
}

/// A material the engine could not model is the bare stock box: the lift is the stock's top
/// plus the clearance and the bare margin.
#[test]
fn without_a_material_model_the_lift_clears_the_stock_box() {
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0),
    ];
    let mut k = rapids(vec![], vec![]);
    k.material = None;
    let linked = link_keep_down(
        &toolpath(mine),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap();
    let h = 0.0 + C + MARGIN;
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 5.0));
    assert!(r.contains(&(v(30.0, 50.0, h), v(70.0, 50.0, h))), "{r:?}");
}

/// A chain the material model cannot take (a move past its piece cap) stops it following the
/// cuts, which only keeps more material; the info says so.
#[test]
fn a_cut_the_model_cannot_take_keeps_more_material_and_says_so() {
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(21.0, 50.0, 2000.0)], 0.0),
        chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0),
        chain(vec![v(70.0, 60.0, -5.0), v(80.0, 60.0, -5.0)], 0.0),
    ];
    let mut k = rapids(vec![], vec![]);
    let linked = link_keep_down(
        &toolpath(mine),
        &params(Retract::Minimum, 2005.0),
        start(2005.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap();
    assert!(k.stopped.is_some());
    assert!(
        info(&linked).contains("stopped following the cuts"),
        "{}",
        info(&linked)
    );
}

/// A `safe_z` too close to a fixture's top under the keep-down rapids is `invalid_value` at the
/// setup's `safe_z`, naming the fixture, its top and the height needed: for a descent beside it
/// and for a traverse at safe_z over it.
#[test]
fn a_safe_z_too_close_to_a_fixture_is_an_error_naming_it() {
    let clamp = |x0: f64| KeepDownFixture {
        name: "the fixture `clamp`".into(),
        bbox: Aabb3 {
            min: v(x0, 0.0, -20.0),
            max: v(x0 + 10.0, 100.0, 4.5),
        },
    };
    let need = 4.5 + C + MARGIN + TOL;
    // A descent within reach of the clamp.
    let near = vec![chain(vec![v(47.0, 50.0, -5.0), v(47.0, 60.0, -5.0)], 0.0)];
    let mut k = rapids(vec![], vec![clamp(50.0)]);
    let e = link_keep_down(
        &toolpath(near),
        &params(Retract::Full, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/clearance/plane/safe_z");
    for says in [
        "safe_z 5 is too low",
        "the fixture `clamp`, whose top is 4.500",
        "over the start of a cut at (47.000, 50.000)",
        &format!("{need:.3}"),
    ] {
        assert!(e.message.contains(says), "{says}: {}", e.message);
    }
    // A traverse at safe_z across it, the cuts on either side out of its reach.
    let apart = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![v(80.0, 50.0, -5.0), v(90.0, 50.0, -5.0)], 0.0),
    ];
    let mut k = rapids(vec![], vec![clamp(50.0)]);
    let e = link_keep_down(
        &toolpath(apart),
        &params(Retract::Full, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap_err();
    assert_eq!(e.pointer, "/setups/0/clearance/plane/safe_z");
    assert!(
        e.message
            .contains("on the way from (30.000, 50.000) to (80.000, 50.000)"),
        "{}",
        e.message
    );
    // The material's top likewise, for a safe_z less than c and the margin above the stock.
    let mut k = rapids(vec![], vec![]);
    let e = link_keep_down(
        &toolpath(vec![chain(vec![v(20.0, 50.0, -5.0)], 0.0)]),
        &params(Retract::Full, 1.02),
        start(1.02),
        &mut k,
        &flat(6.0),
    )
    .unwrap_err();
    assert!(
        e.message.contains("the material, whose top there is 0.000"),
        "{}",
        e.message
    );
}

/// The keep-down rapids check the command's token once per chain.
#[test]
fn the_keep_down_rapids_can_be_cancelled() {
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0),
    ];
    let mut k = rapids(vec![], vec![]);
    k.cancel = Cancel::after(1);
    let e = link_keep_down(
        &toolpath(mine),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
    assert_eq!(e.pointer, OP);
}

/// Without the setup's keep-down rapids (a caller with no material), `minimum` retracts fully
/// between every pair of cuts and says why.
#[test]
fn minimum_without_a_material_retracts_fully_and_says_so() {
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0),
    ];
    let linked = link(&toolpath(mine), &params(Retract::Minimum, 5.0), start(5.0)).unwrap();
    let r = rapid_moves(&linked.items, v(0.0, 0.0, 5.0));
    assert!(
        r.contains(&(v(30.0, 50.0, -5.0), v(30.0, 50.0, 5.0))),
        "{r:?}"
    );
    assert!(info(&linked).contains("retracts fully between every pair"));
}

/// An operation that holds the tool down for the next one (`hold_end`, both `minimum` with one
/// tool) ends low over its last cut; the next, linked from there, lifts to its first cut as
/// between two of its own, without a retract to safe_z.
#[test]
fn the_next_operation_lifts_from_where_the_last_one_held_the_tool() {
    let first = vec![chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0)];
    let second = vec![chain(vec![v(70.0, 50.0, -5.0), v(80.0, 50.0, -5.0)], 0.0)];
    let t = flat(6.0);
    let mut k = rapids(vec![], vec![]);
    k.hold_end = true;
    let a = link_keep_down(
        &toolpath(first),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &t,
    )
    .unwrap();
    assert_eq!(a.end.p, v(30.0, 50.0, -5.0));
    k.hold_end = false;
    let b = link_keep_down(
        &toolpath(second),
        &params(Retract::Minimum, 5.0),
        a.end,
        &mut k,
        &t,
    )
    .unwrap();
    let h = 0.0 + C + MARGIN + TOL;
    let r = rapid_moves(&b.items, a.end.p);
    assert_eq!(
        r.first(),
        Some(&(v(30.0, 50.0, -5.0), v(30.0, 50.0, h))),
        "{r:?}"
    );
    assert!(r.contains(&(v(30.0, 50.0, h), v(70.0, 50.0, h))), "{r:?}");
    assert_eq!(b.end.p, v(80.0, 50.0, 5.0));
    assert_eq!(
        info(&b),
        "minimum: the tool lifts below safe_z between 1 of 1 pairs of cuts"
    );
}

/// The holder clears what a low rapid passes beside (review B2 on #611): deep in a channel, a
/// clamp 11 mm to the side of the path, beyond the shank's reach and the clearance but within
/// the holder's, lifts a tool with a holder of 34 mm 20 mm above the tip until the holder's
/// bottom keeps the clearance and margin over the clamp. A tool without a holder takes the
/// channel's floor.
#[test]
fn a_fixture_beside_the_path_within_the_holder_lifts_the_holder_over_it() {
    let channel = || {
        earlier(
            flat(20.0),
            vec![chain(vec![v(5.0, 50.0, -17.0), v(95.0, 50.0, -17.0)], 0.0)],
        )
    };
    let clamp = KeepDownFixture {
        name: "the fixture `clamp`".into(),
        bbox: Aabb3 {
            min: v(45.0, 61.0, 0.0),
            max: v(55.0, 100.0, 10.0),
        },
    };
    let mine = vec![
        chain(vec![v(20.0, 50.0, -17.0), v(30.0, 50.0, -17.0)], -17.0),
        chain(vec![v(70.0, 50.0, -17.0), v(80.0, 50.0, -17.0)], -17.0),
    ];
    let lift = |t: &Tool| {
        let mut k = rapids(vec![channel()], vec![clamp.clone()]);
        let linked = link_keep_down(
            &toolpath(mine.clone()),
            &params(Retract::Minimum, 15.0),
            start(15.0),
            &mut k,
            t,
        )
        .unwrap();
        let r = rapid_moves(&linked.items, v(0.0, 0.0, 15.0));
        r.iter()
            .find(|(a, b)| a.y == 50.0 && b.y == 50.0 && a.x == 30.0 && b.x == 70.0)
            .map(|(a, _)| a.z)
            .unwrap_or_else(|| panic!("no crossing in {r:?}"))
    };
    let mut held = flat(6.0);
    held.stickout = 20.0;
    held.holder = vec![pathcraft_tool::HolderSection {
        z0: 20.0,
        z1: 50.0,
        d0: 34.0,
        d1: 34.0,
    }];
    let h = lift(&held);
    assert!(
        (h - (10.0 + C + MARGIN + TOL - 20.0)).abs() < 1e-9,
        "the holder's bottom keeps the clearance over the clamp: {h}"
    );
    let bare = lift(&flat(6.0));
    assert!(bare < -15.0, "without a holder the floor sets it: {bare}");
}

/// An operation whose last chain has no path ends at safe_z when it does not hold the tool for
/// the next one (review S3 on #611).
#[test]
fn a_last_chain_without_a_path_still_ends_at_safe_z() {
    let mine = vec![
        chain(vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)], 0.0),
        chain(vec![], 0.0),
    ];
    let mut k = rapids(vec![], vec![]);
    let linked = link_keep_down(
        &toolpath(mine),
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap();
    assert_eq!(linked.end.p, v(30.0, 50.0, 5.0));
}

/// A tilted tool axis is `unsupported_axis_mode` with keep-down rapids too (rule 7), and the
/// material model stays as it was.
#[test]
fn keep_down_linking_refuses_a_tilted_tool_axis() {
    let mut tp = toolpath(vec![chain(
        vec![v(20.0, 50.0, -5.0), v(30.0, 50.0, -5.0)],
        0.0,
    )]);
    tp.axis = UnitVec3::new(Vec3::new(0.0, 1.0, 1.0)).unwrap();
    let mut k = rapids(vec![], vec![]);
    let before = k.material.clone();
    let e = link_keep_down(
        &tp,
        &params(Retract::Minimum, 5.0),
        start(5.0),
        &mut k,
        &flat(6.0),
    )
    .unwrap_err();
    assert_eq!(e.code, "unsupported_axis_mode");
    assert_eq!(k.material, before);
}

/// The body keeps only holder sections wider than every part below them, and merges the rest
/// down to `MAX_PARTS`, each merged part as low as its lowest and as wide as its widest
/// (review on #611: each part costs a heightfield search per rapid).
#[test]
fn the_body_keeps_only_wider_sections_and_caps_them() {
    let section = |z0: f64, d: f64| pathcraft_tool::HolderSection {
        z0,
        z1: z0 + 5.0,
        d0: d,
        d1: d,
    };
    let mut t = flat(6.0);
    t.holder = vec![section(30.0, 20.0), section(20.0, 4.0), section(25.0, 30.0)];
    let b = super::body(&t);
    // The 4 mm section is no wider than the cutter; the 20 mm one, above the 30 mm one, adds
    // nothing.
    assert_eq!(
        b.parts,
        vec![
            BodyPart {
                radius: 3.0,
                above_tip: 0.0
            },
            BodyPart {
                radius: 15.0,
                above_tip: 25.0
            },
            BodyPart {
                radius: f64::INFINITY,
                above_tip: 35.0
            },
        ]
    );
    // A cone of 100 widening sections: at most MAX_PARTS parts, none less demanding than the
    // sections it stands for.
    t.holder = (0..100)
        .map(|k| section(20.0 + k as f64, 8.0 + k as f64))
        .collect();
    let b = super::body(&t);
    assert!(b.parts.len() <= super::MAX_PARTS, "{}", b.parts.len());
    // The part of unknown width above the last section (D124) stays apart and last.
    assert_eq!(
        b.parts.last(),
        Some(&BodyPart {
            radius: f64::INFINITY,
            above_tip: 124.0
        })
    );
    assert!(
        b.parts
            .iter()
            .rev()
            .skip(1)
            .all(|p| p.radius.is_finite() && p.above_tip < 124.0),
        "{:?}",
        b.parts
    );
    for h in &t.holder {
        assert!(
            b.parts
                .iter()
                .any(|p| p.above_tip <= h.z0 && p.radius >= h.d0 / 2.0),
            "{h:?} has no part as low and as wide in {:?}",
            b.parts
        );
    }
}

/// D123: a tool without holder data is of unknown width above its stickout, so a lift keeps its
/// holder face (tip + stickout) the clearance and margin above the setup's highest point, here a
/// fixture 25 mm tall far from the path and taller than the stock: the lift that the channel's
/// floor alone would allow (−8.93) rises to 25 + c + margin − 20. A tool whose holder data shows
/// a narrow holder keeps the low lift.
#[test]
fn a_tool_without_holder_data_keeps_its_holder_face_above_the_highest_fixture() {
    let channel = earlier(
        flat(30.0),
        vec![chain(vec![v(5.0, 50.0, -10.0), v(95.0, 50.0, -10.0)], 0.0)],
    );
    let tower = KeepDownFixture {
        name: "the fixture `tower`".into(),
        bbox: Aabb3 {
            min: v(0.0, 90.0, -20.0),
            max: v(5.0, 100.0, 25.0),
        },
    };
    let mine = vec![
        chain(vec![v(20.0, 50.0, -10.0), v(40.0, 50.0, -10.0)], -10.0),
        chain(vec![v(60.0, 50.0, -10.0), v(80.0, 50.0, -10.0)], -10.0),
    ];
    let lift = |t: &Tool| {
        let mut k = rapids(vec![Arc::clone(&channel)], vec![tower.clone()]);
        let linked = link_keep_down(
            &toolpath(mine.clone()),
            &params(Retract::Minimum, 30.0),
            start(30.0),
            &mut k,
            t,
        )
        .unwrap();
        let r = rapid_moves(&linked.items, v(0.0, 0.0, 30.0));
        r.iter()
            .find(|(a, b)| a.y == 50.0 && b.y == 50.0 && a.x == 40.0 && b.x == 60.0)
            .map(|(a, _)| a.z)
            .unwrap_or_else(|| panic!("no crossing in {r:?}"))
    };
    let mut bare = flat(6.0);
    bare.stickout = 20.0;
    assert!(bare.holder.is_empty());
    let h = lift(&bare);
    assert!(
        (h - (25.0 + C + MARGIN + TOL - 20.0)).abs() < 1e-9,
        "the holder face keeps the clearance over the tower: {h}"
    );
    assert!(h + bare.stickout >= 25.0 + C);
    let mut held = bare.clone();
    held.holder = vec![pathcraft_tool::HolderSection {
        z0: 20.0,
        z1: 50.0,
        d0: 10.0,
        d1: 10.0,
    }];
    let low = lift(&held);
    assert!(
        (low - (-10.0 + C + MARGIN + TOL)).abs() < 1e-9,
        "a known narrow holder keeps the floor's lift: {low}"
    );
}

/// D124: the parts of the holder that the holder data does not describe are of unknown width.
fn holder(stickout: f64, sections: &[(f64, f64, f64)]) -> Vec<BodyPart> {
    let mut t = flat(6.0);
    t.stickout = stickout;
    t.holder = sections
        .iter()
        .map(|&(z0, z1, d)| pathcraft_tool::HolderSection {
            z0,
            z1,
            d0: d,
            d1: d,
        })
        .collect();
    super::body(&t).parts
}

fn part(radius: f64, above_tip: f64) -> BodyPart {
    BodyPart { radius, above_tip }
}

/// D124: a first section starting above the stickout leaves the holder from the stickout up
/// undescribed: an infinite part at the stickout, the section above it redundant.
#[test]
fn a_holder_starting_above_the_stickout_is_of_unknown_width_from_the_stickout() {
    assert_eq!(
        holder(20.0, &[(30.0, 50.0, 34.0)]),
        vec![part(3.0, 0.0), part(f64::INFINITY, 20.0)]
    );
}

/// D124: a gap between two sections is of unknown width from the lower section's top.
#[test]
fn a_gap_between_holder_sections_is_of_unknown_width_from_its_bottom() {
    assert_eq!(
        holder(20.0, &[(20.0, 30.0, 20.0), (35.0, 60.0, 40.0)]),
        vec![part(3.0, 0.0), part(10.0, 20.0), part(f64::INFINITY, 30.0)]
    );
}

/// D124: complete, contiguous holder data from the stickout keeps every described radius up to
/// its top; above the last section (no mark of a spindle nose) the holder is of unknown width.
#[test]
fn complete_holder_data_keeps_its_radii_up_to_the_last_sections_top() {
    assert_eq!(
        holder(
            20.0,
            &[(20.0, 30.0, 20.0), (30.0, 45.0, 32.0), (45.0, 60.0, 50.0)]
        ),
        vec![
            part(3.0, 0.0),
            part(10.0, 20.0),
            part(16.0, 30.0),
            part(25.0, 45.0),
            part(f64::INFINITY, 60.0)
        ]
    );
}

/// D124 in a lift: a holder described only from 30 mm on a tool of stickout 20 keeps its face
/// at 20 mm the clearance and margin above the highest point of the setup (a fixture 25 mm tall
/// far from the path), as a tool without holder data does (D123); with its data complete from
/// the stickout, the narrow holder keeps the channel floor's lift.
#[test]
fn an_undescribed_holder_part_lifts_like_a_tool_without_holder_data() {
    let channel = earlier(
        flat(30.0),
        vec![chain(vec![v(5.0, 50.0, -10.0), v(95.0, 50.0, -10.0)], 0.0)],
    );
    let tower = KeepDownFixture {
        name: "the fixture `tower`".into(),
        bbox: Aabb3 {
            min: v(0.0, 90.0, -20.0),
            max: v(5.0, 100.0, 25.0),
        },
    };
    let mine = vec![
        chain(vec![v(20.0, 50.0, -10.0), v(40.0, 50.0, -10.0)], -10.0),
        chain(vec![v(60.0, 50.0, -10.0), v(80.0, 50.0, -10.0)], -10.0),
    ];
    let lift = |z0: f64| {
        let mut t = flat(6.0);
        t.stickout = 20.0;
        t.holder = vec![pathcraft_tool::HolderSection {
            z0,
            z1: 80.0,
            d0: 10.0,
            d1: 10.0,
        }];
        let mut k = rapids(vec![Arc::clone(&channel)], vec![tower.clone()]);
        let linked = link_keep_down(
            &toolpath(mine.clone()),
            &params(Retract::Minimum, 30.0),
            start(30.0),
            &mut k,
            &t,
        )
        .unwrap();
        let r = rapid_moves(&linked.items, v(0.0, 0.0, 30.0));
        r.iter()
            .find(|(a, b)| a.y == 50.0 && b.y == 50.0 && a.x == 40.0 && b.x == 60.0)
            .map(|(a, _)| a.z)
            .unwrap_or_else(|| panic!("no crossing in {r:?}"))
    };
    let sparse = lift(30.0);
    assert!(
        (sparse - (25.0 + C + MARGIN + TOL - 20.0)).abs() < 1e-9,
        "the undescribed holder from 20 to 30 keeps the clearance over the tower: {sparse}"
    );
    let complete = lift(20.0);
    assert!(
        (complete - (-10.0 + C + MARGIN + TOL)).abs() < 1e-9,
        "complete narrow holder data keeps the floor's lift: {complete}"
    );
}

/// D124 with the cap: twelve contiguous widening sections from the stickout and one more above
/// a gap give at most MAX_PARTS parts: the cutter and the sections merged pairwise, each merged
/// part as low as the lower and as wide as the wider of its pair, all below the gap, and last
/// the part of unknown width at the gap's bottom; the section above the gap adds nothing.
#[test]
fn the_capped_body_keeps_the_unknown_width_part_last_at_the_gaps_bottom() {
    let mut sections: Vec<(f64, f64, f64)> = (0..12)
        .map(|k| {
            let z0 = 20.0 + 2.0 * f64::from(k);
            (z0, z0 + 2.0, 8.0 + 2.0 * f64::from(k))
        })
        .collect();
    sections.push((50.0, 60.0, 40.0));
    let parts = holder(20.0, &sections);
    assert!(parts.len() <= super::MAX_PARTS, "{}", parts.len());
    assert_eq!(
        parts,
        vec![
            part(4.0, 0.0),
            part(6.0, 22.0),
            part(8.0, 26.0),
            part(10.0, 30.0),
            part(12.0, 34.0),
            part(14.0, 38.0),
            part(15.0, 42.0),
            part(f64::INFINITY, 44.0)
        ]
    );
}
