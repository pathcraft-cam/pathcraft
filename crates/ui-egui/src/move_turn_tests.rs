//! M2e.7: *Move / turn* in the 3D view. A drag of an arrow moves the ghost by the snapped
//! amount and a drag of a ring turns it; the real part stays put until *Done*, which runs
//! exactly one `part.transform` (the turns about the pivot, then the move), whose matrix is
//! exact on the grid and at 90°, and which Undo and Redo restore exactly. Moves snap to the
//! grid and to the stock's sides and centre, turns to 15°, and neither with Ctrl held. *Cancel*,
//! Escape and leaving the part send nothing. The button says why it is disabled; *Lay flat* and
//! *Move / turn* are never on together; a drawing gets only the handles it can take, and its
//! disallowed step is never sent.

use crate::Shell;
use crate::arrange::LAY_FLAT;
use crate::arrange::TURN_X;
use crate::arrange::TURN_Z;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::move_turn::*;
use crate::view3d::ViewState;
use crate::view3d::handles::Gizmo;
use crate::view3d::handles::Handle;
use crate::view3d::handles::SnapMark;
use crate::view3d::scene::Bounds;
use egui::Modifiers;
use egui::Pos2;
use serde_json::Value;
use serde_json::json;

const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");
const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");

type Affine = [[f64; 4]; 3];

const IDENTITY: Affine = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// What the Arrange group's *Turn 90° about Z* gives the block (`arrange_tests`): a quarter turn
/// about its centre (50, 30, 10).
const QUARTER_Z: Affine = [
    [0.0, -1.0, 0.0, 80.0],
    [1.0, 0.0, 0.0, -20.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A new job with the 100 × 60 × 20 mm block and its setup `top` (stock: the part plus 2 mm),
/// the block selected, the Geometry tab shown, the view from the top.
fn block_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_part_setup(&mut s, BLOCK_PATH).unwrap();
    s.click("Part block");
    s.click("Geometry");
    s.click("Top");
    h
}

/// The pocket job of corpus 07 (its drawing `plate`), the drawing selected, the Geometry tab
/// shown.
fn drawing_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_pocket_job(&mut s, PART_PATH).unwrap();
    s.click("Part plate");
    s.click("Geometry");
    h
}

fn transform(h: &Harness<'_, Shell>, part: usize) -> Affine {
    match h
        .state()
        .job()
        .and_then(|j| j["parts"][part].get("transform"))
    {
        None | Some(Value::Null) => IDENTITY,
        Some(t) => serde_json::from_value(t.clone()).unwrap(),
    }
}

/// The commands run since the log had `from` entries, by id, but the reads of what changed.
fn ran_since(h: &Harness<'_, Shell>, from: usize) -> Vec<(String, Value)> {
    h.state().log()[from..]
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

fn disabled(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

fn undo_len(h: &Harness<'_, Shell>) -> usize {
    h.state().ws.job.as_ref().map_or(0, |j| j.undo.len())
}

fn mode(h: &Harness<'_, Shell>) -> MoveTurnMode {
    h.state().move_turn_mode().cloned().expect("the mode is on")
}

/// Zooms so that a point of the canvas is `mpp` mm, and lets a frame lay the handles out.
fn zoom(h: &mut Harness<'_, Shell>, mpp: f64) {
    let height = f64::from(h.state().view().canvas().unwrap().height());
    h.state_mut().view_mut().camera_mut().half_height = mpp * height / 2.0;
    h.run();
    let got = h.state().view().mm_per_point().unwrap();
    assert!((got - mpp).abs() < 1e-9, "{got}");
}

fn handles(h: &Harness<'_, Shell>) -> Gizmo {
    h.state()
        .view()
        .handles()
        .cloned()
        .expect("the handles are drawn")
}

/// The middle of the arrow along axis `k`, and its direction on screen.
fn arrow(h: &Harness<'_, Shell>, k: usize) -> (Pos2, egui::Vec2) {
    let [a, b] = handles(h).arrows[k].expect("the arrow is drawn");
    (a.lerp(b, 0.5), (b - a).normalized())
}

/// Drags the arrow along axis `k` by `points` along it, `modifiers` held.
fn drag_arrow(h: &mut Harness<'_, Shell>, k: usize, points: f32, modifiers: Modifiers) {
    let (at, dir) = arrow(h, k);
    let path = [at, at + dir * (points / 3.0), at + dir * points];
    Script::new(h).drag_canvas(DRAG_MOVE, &path, modifiers);
}

/// Drags the ring about axis `k` from its sample `from` to `to` through the samples between.
fn drag_ring(h: &mut Harness<'_, Shell>, k: usize, from: usize, to: usize, modifiers: Modifiers) {
    let ring = handles(h).rings[k].clone();
    assert!(!ring.is_empty(), "the ring about {k} is drawn");
    let path: Vec<Pos2> = (from..=to)
        .step_by(2)
        .chain([to])
        .map(|i| ring[i % ring.len()])
        .collect();
    Script::new(h).drag_canvas(DRAG_TURN, &path, modifiers);
}

/// Presses on `path[0]` and moves along `path` without letting go.
fn hold(h: &mut Harness<'_, Shell>, path: &[Pos2]) {
    h.hover_at(path[0]);
    h.run();
    h.drag_at(path[0]);
    h.run();
    for p in &path[1..] {
        h.hover_at(*p);
        h.run();
    }
}

fn let_go(h: &mut Harness<'_, Shell>, at: Pos2) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
}

fn stock_and_part(h: &Harness<'_, Shell>) -> (Bounds, Bounds) {
    let ViewState::Ready(l) = h.state().view().state() else {
        panic!("the view is loaded");
    };
    let part = l.parts.iter().find(|p| p.id == "block").unwrap().bounds;
    (l.stock.unwrap(), part)
}

/// A drag of the X arrow by 123 points at 0.1 mm a point is a move of 12.3 mm, which snaps to
/// the 2 mm grid: the ghost moves 12 mm, the part stays. *Done* runs one `part.transform` with
/// that move in setup `top`'s frame; the transform is exact, one undo step, and Undo and Redo
/// restore it exactly.
#[test]
fn an_arrow_moves_the_ghost_by_the_snapped_amount_and_done_sends_one_transform() {
    let mut h = block_job();
    let (from, undo) = (h.state().log().len(), undo_len(&h));
    assert!(
        !disabled(&h, MOVE_TURN),
        "{:?}",
        h.state().move_turn_why_not().err()
    );
    Script::new(&mut h).click(MOVE_TURN);
    assert_eq!(
        h.state().log().len(),
        from,
        "Move / turn runs nothing itself"
    );
    assert_eq!(mode(&h).part, "block");
    assert!(disabled(&h, DONE), "nothing to apply yet");
    h.get_by_label("No change yet");
    zoom(&mut h, 0.1);
    let g = handles(&h);
    // From the top: the X and Y arrows and the Z ring; Z end-on, X and Y rings edge-on.
    assert!(g.arrows[0].is_some() && g.arrows[1].is_some() && g.arrows[2].is_none());
    assert!(g.rings[0].is_empty() && g.rings[1].is_empty() && !g.rings[2].is_empty());
    // Hovering the arrow lights it.
    let (at, dir) = arrow(&h, 0);
    h.hover_at(at);
    h.run();
    assert_eq!(h.state().view().handle_hovered(), Some(Handle::Move(0)));
    let raw = crate::view3d::handles::move_amount(&g, 0, at, at + dir * 123.0).unwrap();
    assert!((raw - 12.3).abs() < 1e-3, "{raw}");

    drag_arrow(&mut h, 0, 123.0, Modifiers::NONE);
    assert_eq!(ran_since(&h, from), [], "a drag runs nothing");
    let m = mode(&h);
    assert_eq!(m.offset, [12.0, 0.0, 0.0]);
    assert!(m.turns.is_empty() && m.active.is_none());
    assert_eq!(
        h.state().view().moving().and_then(|s| s.ghost),
        Some([
            [1.0, 0.0, 0.0, 12.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ])
    );
    // The handles follow the ghost; the part stays where it is.
    let moved = handles(&h).centre - g.centre;
    assert!(
        (moved.x - 120.0).abs() < 0.01 && moved.y.abs() < 0.01,
        "{moved:?}"
    );
    assert_eq!(transform(&h, 0), IDENTITY);
    h.get_by_label("Move X +12 mm, Y 0 mm, Z 0 mm");

    Script::new(&mut h).click(DONE);
    assert_eq!(
        ran_since(&h, from),
        [(
            "part.transform".to_owned(),
            json!({ "part": "block", "setup": "top", "steps": [
                { "move": { "by": [12.0, 0.0, 0.0] } }
            ] })
        )]
    );
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    let want = [
        [1.0, 0.0, 0.0, 12.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    assert_eq!(transform(&h, 0), want);
    assert_eq!(undo_len(&h), undo + 1, "one undo step");
    assert!(h.state().move_turn_mode().is_none());
    assert!(h.state().view().moving().is_none());
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("Undo");
    assert_eq!(transform(&h, 0), IDENTITY);
    Script::new(&mut h).click("Redo");
    assert_eq!(transform(&h, 0), want);
}

/// A drag of the Z ring a quarter turn round is +90° about Z (counter-clockwise seen from
/// above): *Done* sends the turn about the pivot, and the matrix is exactly the Arrange group's
/// quarter turn. A move and a turn send the turn, then the move, in one `part.transform`.
#[test]
fn a_ring_turns_exactly_and_a_move_and_a_turn_are_one_transform() {
    let mut h = block_job();
    let from = h.state().log().len();
    Script::new(&mut h).click(MOVE_TURN);
    zoom(&mut h, 0.1);
    // 16 of the ring's 64 samples: a quarter turn.
    drag_ring(&mut h, 2, 2, 18, Modifiers::NONE);
    let m = mode(&h);
    assert_eq!(m.turns, [(2, 90.0)]);
    assert_eq!(m.offset, [0.0; 3]);
    h.get_by_label("Turn 90° about Z");
    let ghost = h.state().view().moving().and_then(|s| s.ghost).unwrap();
    assert_eq!(
        [
            ghost[0][..3].to_vec(),
            ghost[1][..3].to_vec(),
            ghost[2][..3].to_vec()
        ],
        [
            vec![0.0, -1.0, 0.0],
            vec![1.0, 0.0, 0.0],
            vec![0.0, 0.0, 1.0]
        ]
    );
    let pivot = m.pivot;
    Script::new(&mut h).click(DONE);
    assert_eq!(
        ran_since(&h, from),
        [(
            "part.transform".to_owned(),
            json!({ "part": "block", "setup": "top", "steps": [
                { "turn": { "axis": "z", "degrees": 90, "about": pivot } }
            ] })
        )]
    );
    assert_eq!(transform(&h, 0), QUARTER_Z);
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("Undo");
    s.click("Geometry");
    assert_eq!(transform(&h, 0), IDENTITY);

    // A move along X, then the turn about the moved centre: the turn about the pivot, then the
    // move.
    let from = h.state().log().len();
    Script::new(&mut h).click(MOVE_TURN);
    zoom(&mut h, 0.1);
    drag_arrow(&mut h, 0, 123.0, Modifiers::NONE);
    drag_ring(&mut h, 2, 2, 18, Modifiers::NONE);
    let m = mode(&h);
    assert_eq!(
        (m.offset, m.turns.clone()),
        ([12.0, 0.0, 0.0], vec![(2, 90.0)])
    );
    h.get_by_label("Move X +12 mm, Y 0 mm, Z 0 mm; turn 90° about Z");
    Script::new(&mut h).click(DONE);
    assert_eq!(
        ran_since(&h, from),
        [(
            "part.transform".to_owned(),
            json!({ "part": "block", "setup": "top", "steps": [
                { "turn": { "axis": "z", "degrees": 90, "about": m.pivot } },
                { "move": { "by": [12.0, 0.0, 0.0] } }
            ] })
        )]
    );
    let mut want = QUARTER_Z;
    want[0][3] += 12.0;
    assert_eq!(transform(&h, 0), want);
}

/// A move snaps to the stock's sides and centre near them (the banner names the snap, the view
/// outlines that plane of the stock), to the grid elsewhere, and to neither with Ctrl held; a
/// turn snaps to 15°, and to 0.01° with Ctrl held.
#[test]
fn moves_snap_to_the_stock_and_the_grid_and_turns_to_15_degrees() {
    let mut h = block_job();
    let from = h.state().log().len();
    Script::new(&mut h).click(MOVE_TURN);
    // 0.5 mm a point: the stock snaps within 5 mm, the grid is 10 mm.
    zoom(&mut h, 0.5);
    let (stock, part) = stock_and_part(&h);
    // The part's left side 3 mm short of the stock's right side, held: it snaps there.
    let want = stock.max[0] - part.min[0];
    let (at, dir) = arrow(&h, 0);
    let to = at + dir * ((want - 3.0) / 0.5) as f32;
    hold(&mut h, &[at, at.lerp(to, 0.5), to]);
    let a = mode(&h).active.unwrap();
    assert_eq!(a.handle, Handle::Move(0));
    assert_eq!(a.value, pathcraft_engine::transform::on_grid(want));
    assert_eq!(
        a.snap,
        Snap::Stock {
            axis: 0,
            part: Side::Low,
            stock: Side::High,
            at: stock.max[0]
        }
    );
    assert_eq!(
        h.state().view().moving().and_then(|s| s.snap),
        Some(SnapMark {
            axis: 0,
            at: stock.max[0]
        })
    );
    h.get_by_label("Snapped: the part's left side on the stock's right side");
    let_go(&mut h, to);
    assert_eq!(
        mode(&h).offset[0],
        pathcraft_engine::transform::on_grid(want)
    );
    assert!(h.state().view().moving().and_then(|s| s.snap).is_none());

    // Back to the stock's middle: the part's left side on it, from 2 mm short of it (the
    // part's middle on the stock's right side is 2 mm beyond).
    let back = (stock.min[0] + stock.max[0]) / 2.0 - part.min[0];
    let now = mode(&h).offset[0];
    drag_arrow(
        &mut h,
        0,
        ((back - now - 2.0) / 0.5) as f32,
        Modifiers::NONE,
    );
    assert_eq!(
        mode(&h).offset[0],
        pathcraft_engine::transform::on_grid(back)
    );
    h.get_by_label("Move X +50 mm, Y 0 mm, Z 0 mm");

    // Far from the stock's sides: the grid. 0.1 mm a point: a grid of 2 mm, the stock within
    // 1 mm.
    Script::new(&mut h).click(CANCEL);
    Script::new(&mut h).click(MOVE_TURN);
    zoom(&mut h, 0.1);
    drag_arrow(&mut h, 1, 123.0, Modifiers::NONE);
    assert_eq!(mode(&h).offset, [0.0, 12.0, 0.0]);
    // With Ctrl: on the engine's grid only.
    drag_arrow(&mut h, 1, 31.0, Modifiers::COMMAND);
    let y = mode(&h).offset[1];
    assert!((y - 15.1).abs() < 1e-3, "{y}");
    assert_eq!(y, pathcraft_engine::transform::on_grid(y));

    // A turn of 28.125° snaps to 30°; with Ctrl it stays, to 0.01°.
    drag_ring(&mut h, 2, 2, 7, Modifiers::NONE);
    assert_eq!(mode(&h).turns, [(2, 30.0)]);
    drag_ring(&mut h, 2, 2, 7, Modifiers::COMMAND);
    let (k, d) = mode(&h).turns[0];
    assert_eq!(k, 2);
    assert!((d - 58.125).abs() < 0.02, "{d}");
    assert_eq!((d * 100.0).round() / 100.0, d);
    assert_ne!(d % 15.0, 0.0);
    // Cancel: nothing was sent.
    Script::new(&mut h).click(CANCEL);
    assert_eq!(ran_since(&h, from), []);
    assert_eq!(transform(&h, 0), IDENTITY);
}

/// Escape, *Cancel* and another node selected end the mode, drop the ghost and send nothing.
#[test]
fn cancel_escape_and_leaving_the_part_send_nothing() {
    let mut h = block_job();
    let (from, undo) = (h.state().log().len(), undo_len(&h));
    for end in ["Escape", CANCEL, "select another node"] {
        Script::new(&mut h).click(MOVE_TURN);
        zoom(&mut h, 0.1);
        drag_arrow(&mut h, 0, 123.0, Modifiers::NONE);
        drag_ring(&mut h, 2, 2, 18, Modifiers::NONE);
        assert!(mode(&h).pending(), "{end}");
        assert!(h.state().view().moving().is_some_and(|s| s.ghost.is_some()));
        match end {
            "Escape" => {
                Script::new(&mut h).key("Escape", Modifiers::NONE, egui::Key::Escape);
            }
            "select another node" => {
                crate::harness::click_tree_space(&mut Script::new(&mut h));
            }
            label => Script::new(&mut h).click(label),
        }
        assert!(h.state().move_turn_mode().is_none(), "{end}");
        assert!(
            h.state().view().moving().is_none(),
            "{end}: the ghost is gone"
        );
        assert_eq!(ran_since(&h, from), [], "{end}");
        assert_eq!(transform(&h, 0), IDENTITY, "{end}");
        assert_eq!(undo_len(&h), undo, "{end}");
        Script::new(&mut h).click("Part block");
    }
}

/// The button says why it is disabled: no job, no part, fields not applied, *Lay flat* on, the
/// mode on already, the 3D view without the part. While the mode is on, *Lay flat* and the
/// other Arrange buttons wait for it; *Done* waits for a drag.
#[test]
fn the_button_says_why_it_is_disabled_and_the_modes_exclude_each_other() {
    let reason = |h: &Harness<'_, Shell>| h.state().move_turn_why_not().err();
    let mut h = harness_sized(shell_with(MemHost::default()), TALL);
    Script::new(&mut h).click("Geometry");
    assert!(disabled(&h, MOVE_TURN));
    assert_eq!(reason(&h).as_deref(), Some("Open a job first"));

    let mut h = block_job();
    crate::harness::click_tree_space(&mut Script::new(&mut h));
    assert!(disabled(&h, MOVE_TURN));
    assert_eq!(
        reason(&h).as_deref(),
        Some("Select a part first, in the job tree or the 3D view")
    );
    Script::new(&mut h).click("Part block");
    Script::new(&mut h).type_into("Position (mm) x", "5");
    assert_eq!(
        reason(&h).as_deref(),
        Some("Apply the part's changed fields first (Apply part)")
    );
    Script::new(&mut h).click("Reset all: part");
    Script::new(&mut h).click("Geometry");
    assert!(!disabled(&h, MOVE_TURN), "{:?}", reason(&h));

    // Lay flat on: Move / turn waits; and the other way round.
    Script::new(&mut h).click(LAY_FLAT);
    assert!(disabled(&h, MOVE_TURN));
    assert_eq!(
        reason(&h).as_deref(),
        Some("Laying flat now: click a face of the part in the 3D view, or Escape")
    );
    Script::new(&mut h).key("Escape", Modifiers::NONE, egui::Key::Escape);
    Script::new(&mut h).click(MOVE_TURN);
    assert!(h.state().lay_flat_mode().is_none());
    let moving = "Moving now: Done or Cancel in the 3D view first (the move was worked out \
                  from where the part is)";
    for label in [LAY_FLAT, TURN_X, TURN_Z] {
        assert!(disabled(&h, label), "{label}");
        assert_eq!(
            h.state().arrange_why_not(label).err().as_deref(),
            Some(moving)
        );
    }
    assert!(disabled(&h, MOVE_TURN));
    assert_eq!(
        reason(&h).as_deref(),
        Some("Moving now: drag the handles in the 3D view, then Done or Cancel")
    );
    assert!(disabled(&h, DONE));
    Script::new(&mut h).click(CANCEL);
    assert!(!disabled(&h, LAY_FLAT));

    // The 3D view without the part.
    h.state_mut()
        .view_mut()
        .load(Err(pathcraft_engine::CommandError::new(
            "internal", "no scene",
        )));
    h.run();
    assert!(disabled(&h, MOVE_TURN));
    assert_eq!(
        reason(&h).as_deref(),
        Some("The 3D view does not show part block yet")
    );
}

/// A drawing gets the three arrows and the ring about Z, never a ring that would tilt it;
/// its turn about Z is sent and keeps it level; a step it cannot take is never sent.
#[test]
fn a_drawing_gets_only_the_handles_it_can_take() {
    let mut h = drawing_job();
    Script::new(&mut h).click("Iso");
    assert!(
        !disabled(&h, MOVE_TURN),
        "{:?}",
        h.state().move_turn_why_not().err()
    );
    let from = h.state().log().len();
    Script::new(&mut h).click(MOVE_TURN);
    assert_eq!(mode(&h).allowed, [true, true, true, false, false, true]);
    let g = handles(&h);
    assert!(g.arrows.iter().all(Option::is_some), "{:?}", g.arrows);
    assert!(g.rings[0].is_empty() && g.rings[1].is_empty() && !g.rings[2].is_empty());

    Script::new(&mut h).click("Top");
    zoom(&mut h, 0.1);
    drag_ring(&mut h, 2, 2, 18, Modifiers::NONE);
    assert_eq!(mode(&h).turns, [(2, 90.0)]);
    Script::new(&mut h).click(DONE);
    let ran = ran_since(&h, from);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].0, "part.transform");
    assert_eq!(ran[0].1["steps"][0]["turn"]["axis"], "z");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    let t = transform(&h, 0);
    assert!(
        pathcraft_engine::transform::keeps_drawing_level(&t),
        "{t:?}"
    );

    // A tilt slipped into the steps is refused before anything is sent.
    let from = h.state().log().len();
    Script::new(&mut h).click(MOVE_TURN);
    if let Some(m) = h.state_mut().move_turn.as_mut() {
        m.turns.push((0, 90.0));
    }
    h.run();
    Script::new(&mut h).click(DONE);
    assert_eq!(ran_since(&h, from), []);
    let note = mode(&h).note.unwrap();
    assert!(note.starts_with("Part `plate` is a 2D drawing"), "{note}");
}
