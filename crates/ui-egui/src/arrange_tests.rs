//! M2e.6: the Geometry tab's Arrange group. Each button runs exactly one `part.transform` with
//! its step in the selected setup's workpiece frame, the matrix comes out exact, and Undo and
//! Redo restore it exactly; the buttons are disabled with the reason without a part selected
//! and where a drawing cannot take the step (the engine's own rule); *Lay flat* turns a clicked
//! face down, and Escape, Cancel and clicks off the part change nothing.

use crate::Shell;
use crate::arrange::*;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::view3d::face::FacePick;
use serde_json::Value;
use serde_json::json;

const BLOCK_STL: &[u8] = include_bytes!("../../../corpus/01-block/part.stl");
const BLOCK_PATH: &str = "/w/block.stl";
const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = "/w/plate.dxf";

type Affine = [[f64; 4]; 3];

const IDENTITY: Affine = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A new job with the 100 × 60 × 20 mm block (from the job frame's zero) and its setup `top`,
/// the block selected and the Geometry tab shown.
fn block_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_part_setup(&mut s, BLOCK_PATH).unwrap();
    s.click("Part block");
    s.click("Geometry");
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

/// Each turn and mirror: one `part.transform` with its step in setup `top`'s frame, the exact
/// matrix about the block's centre (50, 30, 10), one undo step that Undo takes back to the
/// identity exactly and Redo makes again.
#[test]
fn each_button_runs_one_part_transform_with_an_exact_matrix_and_undoes_exactly() {
    let mut h = block_job();
    let cases: [(&str, Value, Affine); 5] = [
        (
            TURN_X,
            json!({ "turn": { "axis": "x", "degrees": 90 } }),
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0, 40.0],
                [0.0, 1.0, 0.0, -20.0],
            ],
        ),
        (
            TURN_Y,
            json!({ "turn": { "axis": "y", "degrees": 90 } }),
            [
                [0.0, 0.0, 1.0, 40.0],
                [0.0, 1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0, 60.0],
            ],
        ),
        (
            TURN_Z,
            json!({ "turn": { "axis": "z", "degrees": 90 } }),
            [
                [0.0, -1.0, 0.0, 80.0],
                [1.0, 0.0, 0.0, -20.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
        ),
        (
            MIRROR_X,
            json!({ "mirror": { "axis": "x" } }),
            [
                [-1.0, 0.0, 0.0, 100.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
        ),
        (
            MIRROR_Y,
            json!({ "mirror": { "axis": "y" } }),
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, -1.0, 0.0, 60.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
        ),
    ];
    for (label, step, want) in cases {
        assert_eq!(transform(&h, 0), IDENTITY, "{label}");
        let (from, undo) = (h.state().log().len(), undo_len(&h));
        assert!(
            !disabled(&h, label),
            "{label}: {:?}",
            h.state().arrange_why_not(label)
        );
        Script::new(&mut h).click(label);
        assert_eq!(
            ran_since(&h, from),
            [(
                "part.transform".to_owned(),
                json!({ "part": "block", "setup": "top", "steps": [step] })
            )],
            "{label}"
        );
        // Standing on its end the block's stock is taller than the machine travels: a notice.
        let problems = h.state().problem_lines();
        assert!(
            problems.iter().all(|p| p.starts_with("stock_over_travel")),
            "{label}: {problems:?}"
        );
        assert_eq!(transform(&h, 0), want, "{label}");
        assert_eq!(undo_len(&h), undo + 1, "{label}: one undo step");
        // The part stays selected; Undo and Redo are exact.
        let mut s = Script::new(&mut h);
        s.click("Job");
        s.click("Undo");
        assert_eq!(transform(&h, 0), IDENTITY, "{label}: undo");
        Script::new(&mut h).click("Redo");
        assert_eq!(transform(&h, 0), want, "{label}: redo");
        let mut s = Script::new(&mut h);
        s.click("Undo");
        s.click("Geometry");
        assert_eq!(undo_len(&h), undo, "{label}");
    }
    // Four quarter turns are the identity again, exactly (the job then states none).
    for _ in 0..4 {
        Script::new(&mut h).click(TURN_Y);
    }
    assert_eq!(transform(&h, 0), IDENTITY);
}

/// Without a job, without a part selected, and on a drawing for the steps it cannot take, the
/// buttons are disabled and their tooltips say why; the drawing's reason is the engine's, which
/// refuses the same step with it.
#[test]
fn the_buttons_say_why_they_are_disabled() {
    // No job.
    let mut h = harness_sized(shell_with(MemHost::default()), TALL);
    Script::new(&mut h).click("Geometry");
    for label in STEPS.iter().chain([&LAY_FLAT]) {
        assert!(disabled(&h, label), "{label}");
        assert_eq!(
            h.state().arrange_why_not(label).err().as_deref(),
            Some("Open a job first")
        );
    }

    // No part selected: the setup is, after the block job is built.
    let mut h = block_job();
    crate::harness::click_tree_space(&mut Script::new(&mut h));
    let no_part = "Select a part first, in the job tree or the 3D view";
    for label in STEPS.iter().chain([&LAY_FLAT]) {
        assert!(disabled(&h, label), "{label}");
        assert_eq!(
            h.state().arrange_why_not(label).err().as_deref(),
            Some(no_part)
        );
    }
    h.get_by_label(TURN_X).hover();
    h.run();
    h.get_by_label(no_part);
    // The part's editor holding a value not applied: the step would replace it.
    Script::new(&mut h).click("Part block");
    Script::new(&mut h).type_into("Position (mm) x", "5");
    assert_eq!(
        h.state().arrange_why_not(TURN_Z).err().as_deref(),
        Some("Apply the part's changed fields first (Apply part)")
    );

    // A drawing: it turns about Z and mirrors in its plane, never tilts, and has no faces.
    let mut h = drawing_job();
    let tilt = "Part `plate` is a 2D drawing, which can only turn about Z, mirror in its plane, \
                scale uniformly and move";
    for label in [TURN_X, TURN_Y] {
        assert!(disabled(&h, label), "{label}");
        assert_eq!(
            h.state().arrange_why_not(label).err().as_deref(),
            Some(tilt)
        );
    }
    assert_eq!(
        h.state().arrange_why_not(LAY_FLAT).err().as_deref(),
        Some("Part plate is a 2D drawing: it lies in its plane and has no faces to lay down")
    );
    assert!(disabled(&h, LAY_FLAT));
    h.get_by_label(TURN_Y).hover();
    h.run();
    h.get_by_label(tilt);
    // The command refuses the step with the same words.
    let e = h
        .state_mut()
        .call(
            "part.transform",
            json!({ "part": "plate", "setup": "top", "steps": [step(TURN_X).unwrap()] }),
        )
        .unwrap_err();
    assert_eq!(e.code, pathcraft_engine::code::UNSUPPORTED);
    assert!(e.message.ends_with(&tilt[1..]), "{}", e.message);
    // What it can take runs, and the drawing stays level.
    for label in [TURN_Z, MIRROR_X, MIRROR_Y] {
        assert!(!disabled(&h, label), "{label}");
        let from = h.state().log().len();
        Script::new(&mut h).click(label);
        let ran = ran_since(&h, from);
        assert_eq!(ran.len(), 1, "{label}: {ran:?}");
        assert_eq!(ran[0].0, "part.transform");
        assert!(h.state().problem_lines().is_empty(), "{label}");
        let t = transform(&h, 0);
        assert!(
            pathcraft_engine::transform::keeps_drawing_level(&t),
            "{t:?}"
        );
    }
}

/// *Lay flat*: the mode starts with a banner, the block offers its six faces, the one under the
/// pointer lights up (the top), and a click on it runs one `part.transform` that turns it down: half a
/// turn about X through the block's centre, exactly. The mode then ends; Undo restores the
/// transform exactly.
#[test]
fn lay_flat_turns_the_clicked_face_down() {
    let mut h = block_job();
    let from = h.state().log().len();
    Script::new(&mut h).click(LAY_FLAT);
    assert_eq!(h.state().log().len(), from, "Lay flat runs nothing itself");
    assert_eq!(
        h.state().lay_flat_mode().map(|m| m.part.as_str()),
        Some("block")
    );
    assert_eq!(h.state().view().laying(), Some("block"));
    h.get_by_label(crate::lay_flat::CANCEL);
    h.get_by_label("Lay flat: click a face of block to turn it down");
    // While it is on, the button says so.
    assert!(disabled(&h, LAY_FLAT));
    let top = crate::harness::face_pos(h.state_mut(), "block", [0.0, 0.0, 1.0]).unwrap();
    Script::new(&mut h).hover_at("hover the top face", top);
    match h.state().view().face_hovered() {
        Some(FacePick::Face(f)) => assert_eq!(f.normal, [0.0, 0.0, 1.0]),
        other => panic!("{other:?}"),
    }
    assert_eq!(h.state_mut().view_mut().offered_facets(), 6);
    assert!(h.state().view().lit_facet().is_some());
    let undo = undo_len(&h);
    Script::new(&mut h).click_at(crate::lay_flat::CLICK_FACE, top, egui::Modifiers::NONE);
    assert_eq!(
        ran_since(&h, from),
        [(
            "part.transform".to_owned(),
            json!({ "part": "block", "setup": "top", "steps": [
                { "lay_flat": { "face": [0.0, 0.0, 1.0] } }
            ] })
        )]
    );
    assert!(h.state().problem_lines().is_empty());
    assert_eq!(
        transform(&h, 0),
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 60.0],
            [0.0, 0.0, -1.0, 20.0]
        ]
    );
    assert_eq!(undo_len(&h), undo + 1);
    assert!(h.state().lay_flat_mode().is_none());
    assert_eq!(h.state().view().laying(), None);
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click("Undo");
    assert_eq!(transform(&h, 0), IDENTITY);
    let mut s = Script::new(&mut h);
    s.click("Redo");
    assert_eq!(transform(&h, 0)[2], [0.0, 0.0, -1.0, 20.0]);

    // A side face from the front view: its normal is −Y; laying it down is a quarter turn
    // about X, exact.
    let mut s = Script::new(&mut h);
    s.click("Undo");
    s.click("Geometry");
    s.click("Front");
    s.click(LAY_FLAT);
    let front = crate::harness::face_pos(h.state_mut(), "block", [0.0, -1.0, 0.0]).unwrap();
    Script::new(&mut h).click_at(crate::lay_flat::CLICK_FACE, front, egui::Modifiers::NONE);
    assert_eq!(
        transform(&h, 0),
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 40.0],
            [0.0, 1.0, 0.0, -20.0]
        ]
    );
}

/// Escape, Cancel and leaving the part end the mode and change nothing; a click beside the
/// part runs nothing and says why, and the mode goes on.
#[test]
fn escape_cancel_and_clicks_off_the_part_change_nothing() {
    let mut h = block_job();
    let from = h.state().log().len();
    Script::new(&mut h).click(LAY_FLAT);
    let empty = crate::harness::empty_view_pos(h.state()).unwrap();
    Script::new(&mut h).click_at("click beside the block", empty, egui::Modifiers::NONE);
    assert_eq!(
        h.state().lay_flat_mode().and_then(|m| m.note.as_deref()),
        Some("Nothing there: click a face of the part")
    );
    h.get_by_label("Nothing there: click a face of the part");
    Script::new(&mut h).key("Escape", egui::Modifiers::NONE, egui::Key::Escape);
    assert!(h.state().lay_flat_mode().is_none());
    assert_eq!(h.state().view().laying(), None);
    // Cancel on the banner.
    Script::new(&mut h).click(LAY_FLAT);
    Script::new(&mut h).click(crate::lay_flat::CANCEL);
    assert!(h.state().lay_flat_mode().is_none());
    // Another node selected: the mode ends as Cancel.
    Script::new(&mut h).click(LAY_FLAT);
    crate::harness::click_tree_space(&mut Script::new(&mut h));
    assert!(h.state().lay_flat_mode().is_none());
    // Not one command ran, and the transform is as it was.
    assert_eq!(ran_since(&h, from), []);
    assert_eq!(transform(&h, 0), IDENTITY);
    // The part hidden: a click picks no face and says why.
    Script::new(&mut h).click("Part block");
    Script::new(&mut h).click(LAY_FLAT);
    let top = crate::harness::face_pos(h.state_mut(), "block", [0.0, 0.0, 1.0]).unwrap();
    // The Parts group's eye hides every part's body.
    Script::new(&mut h).click(crate::job_tree::HIDE_PARTS);
    Script::new(&mut h).click_at("click the hidden top", top, egui::Modifiers::NONE);
    assert_eq!(ran_since(&h, from), []);
    assert!(
        h.state()
            .lay_flat_mode()
            .and_then(|m| m.note.as_deref())
            .is_some_and(|n| n.starts_with("The parts are hidden")),
        "{:?}",
        h.state().lay_flat_mode()
    );
}

/// An L, 10 thick (binary STL, made here): a 60 × 10 leg along X at the back and a 10 × 10 one
/// on its left end reaching to the front (y = 0), so the hull bridges the notch with a facet
/// facing the front.
fn l_stl() -> Vec<u8> {
    use pathcraft_geom::Vec3;
    let poly = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [60.0, 10.0],
        [60.0, 20.0],
        [0.0, 20.0],
    ];
    let n = poly.len() as u32;
    let mut vs: Vec<Vec3> = poly.iter().map(|p| Vec3::new(p[0], p[1], 0.0)).collect();
    vs.extend(poly.iter().map(|p| Vec3::new(p[0], p[1], 10.0)));
    let mut ts = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        ts.push([i, j, n + j]);
        ts.push([i, n + j, n + i]);
    }
    // The caps: fans from the inner corner (10, 10), from which the L is star-shaped.
    let f = 2;
    for k in 1..n - 1 {
        let (a, b) = ((f + k) % n, (f + k + 1) % n);
        ts.push([f, b, a]);
        ts.push([n + f, n + a, n + b]);
    }
    pathcraft_mesh::stl::write_binary(&pathcraft_mesh::Mesh::new(vs, ts).unwrap())
}

/// M2g.7: an L offers the facets of its hull it rests on: both sides, the back, the hull's facet
/// across the notch and both ends but the short leg's (the centre falls far beside it). Seen
/// from the front, the short leg's end is not offered and a click there runs nothing; the
/// bridging facet lights up under the pointer and a click lays it down: one `part.transform`
/// with its normal, which the matrix turns to −Z.
#[test]
fn lay_flat_offers_the_hull_facets_an_l_rests_on() {
    let mut host = MemHost::default();
    host.files.insert("/w/l.stl".to_owned(), l_stl());
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_part_setup(&mut s, "/w/l.stl").unwrap();
    s.click("Part l");
    s.click("Geometry");
    s.click("Front");
    let from = h.state().log().len();
    Script::new(&mut h).click(LAY_FLAT);
    assert_eq!(h.state_mut().view_mut().laying_problem(), None);
    assert_eq!(h.state_mut().view_mut().offered_facets(), 6);
    // The short leg's end faces the front (−Y) and is not offered.
    let view = h.state_mut().view_mut();
    let offered: Vec<[f64; 3]> = (0..6)
        .filter_map(|i| view.offered_facet(i))
        .map(|f| f.0)
        .collect();
    assert!(!offered.contains(&[0.0, -1.0, 0.0]), "{offered:?}");
    assert!(offered.contains(&[0.0, 1.0, 0.0]), "{offered:?}");
    // The bridge: its normal is (1, −5, 0) / √26.
    let bridge = (0..6)
        .find(|&i| {
            view.offered_facet(i)
                .is_some_and(|f| f.0[0] > 0.0 && f.0[1] < 0.0)
        })
        .unwrap();
    let (normal, centroid) = view.offered_facet(bridge).unwrap();
    let want = [1.0 / 26f64.sqrt(), -5.0 / 26f64.sqrt(), 0.0];
    assert!(
        (0..3).all(|k| (normal[k] - want[k]).abs() < 1e-12),
        "{normal:?}"
    );
    // The short leg's end, at its middle: a hover says it would not rest there, a click runs
    // nothing and says why.
    let shift = [centroid[0] - 35.0, centroid[1] - 5.0, centroid[2] - 5.0];
    let end = view
        .screen_pos([5.0 + shift[0], 0.0 + shift[1], 5.0 + shift[2]])
        .unwrap();
    assert_eq!(view.face_at(end), FacePick::NotOffered);
    Script::new(&mut h).click_at("click the short leg's end", end, egui::Modifiers::NONE);
    assert_eq!(ran_since(&h, from), []);
    assert_eq!(
        h.state().lay_flat_mode().and_then(|m| m.note.as_deref()),
        Some("The part would tip off that side: click a lit facet")
    );
    // The bridge under the pointer lights up; a click lays it down.
    let at = crate::harness::face_pos(h.state_mut(), "l", normal).unwrap();
    Script::new(&mut h).hover_at("hover the bridge", at);
    assert_eq!(h.state().view().lit_facet(), Some(bridge));
    Script::new(&mut h).click_at(crate::lay_flat::CLICK_FACE, at, egui::Modifiers::NONE);
    let ran = ran_since(&h, from);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(
        ran[0].1,
        json!({ "part": "l", "setup": "top", "steps": [{ "lay_flat": { "face": normal } }] })
    );
    assert!(h.state().problem_lines().is_empty());
    let t = transform(&h, 0);
    let down: Vec<f64> = (0..3)
        .map(|r| (0..3).map(|c| t[r][c] * normal[c]).sum())
        .collect();
    assert!(
        down[0].abs() < 1e-12 && down[1].abs() < 1e-12 && (down[2] + 1.0).abs() < 1e-12,
        "{t:?}"
    );
    assert!(h.state().lay_flat_mode().is_none());
}

/// M2g.7: an open box (a 40 × 30 × 20 tray without its lid) has no volume centroid: the banner
/// says the centre is estimated from the surface and why, and the facets are still offered (its
/// bottom and four sides; the open top is the hull's but the centre lies below it, nearer the
/// bottom, so it is offered too).
#[test]
fn lay_flat_says_when_the_centre_is_estimated() {
    use pathcraft_geom::Vec3;
    let corner = |k: u32| {
        let b = |i: u32, s: f64| if k & (1 << i) != 0 { s } else { 0.0 };
        Vec3::new(b(0, 40.0), b(1, 30.0), b(2, 20.0))
    };
    let vs: Vec<Vec3> = (0..8).map(corner).collect();
    // Outward: bottom, front, back, left, right; no top.
    let ts = vec![
        [0, 2, 3],
        [0, 3, 1],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let stl = pathcraft_mesh::stl::write_binary(&pathcraft_mesh::Mesh::new(vs, ts).unwrap());
    let mut host = MemHost::default();
    host.files.insert("/w/tray.stl".to_owned(), stl);
    let mut h = harness_sized(shell_with(host), TALL);
    let mut s = Script::new(&mut h);
    crate::harness::build_part_setup(&mut s, "/w/tray.stl").unwrap();
    s.click("Part tray");
    s.click("Geometry");
    Script::new(&mut h).click(LAY_FLAT);
    let words = "Centre of mass estimated from the surface: the mesh is not closed; check the part \
                 rests as shown";
    assert_eq!(
        h.state_mut().view_mut().laying_estimate().as_deref(),
        Some(words)
    );
    h.get_by_label(words);
    assert_eq!(h.state_mut().view_mut().laying_problem(), None);
    assert_eq!(h.state_mut().view_mut().offered_facets(), 6);
}
