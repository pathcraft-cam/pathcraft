//! M2b.6 through the headless harness: hovering and clicking in the 3D view, the selection in
//! the inspector and the left panel, "Use picked contours" as one `op.update`, a picked
//! segment's G-code line, playback, and scenes where there is nothing to pick.

use crate::BottomTab;
use crate::LeftTab;
use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::selection::CLEAR_PICKS;
use crate::selection::USE_PICKED_CONTOURS;
use crate::selection::contour_changes;
use crate::view3d::pick::Picked;
use egui::Modifiers;
use pathcraft_engine::preview::MoveClass;
use serde_json::json;

const POCKET_JOB: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/job.json");
const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");

/// The corpus pocket job (07) open in a shell, laid out tall.
fn pocket<'a>() -> Harness<'a, Shell> {
    let mut host = MemHost::default();
    host.files.insert("/w/job.json".into(), POCKET_JOB.to_vec());
    host.files.insert("/w/part.dxf".into(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

/// The screen position of the middle of curve `curve`'s first chord of drawing `part`.
fn contour_pos(h: &Harness<'_, Shell>, part: &str, curve: usize) -> egui::Pos2 {
    crate::harness::contour_pos(h.state(), part, curve).unwrap()
}

#[test]
fn a_picked_contour_becomes_the_operations_geometry_selection() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    s.click("Geometry & operations");
    s.click("pocket · pocket · flat6");
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    let pos = contour_pos(s.h, "plate", 0);
    let contour = Picked::Contour {
        part: "plate".into(),
        curve: 0,
    };

    // Hovering highlights it; nothing is selected and nothing runs.
    let before = s.shell().log().len();
    s.hover_at("hover", pos);
    assert_eq!(s.shell().view().hovered(), Some(&contour));
    assert!(s.shell().view().selection().is_empty());

    // A click picks it: the operation being edited stays selected, the left panel marks the
    // drawing, the inspector offers to use it.
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().log().len(), before, "picking runs no command");
    assert_eq!(
        s.shell().view().selection().contours,
        Some(("plate".into(), vec![0]))
    );
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    assert_eq!(s.shell().left_tab(), LeftTab::GeometryOps);
    s.h.get_by_label("Picked in the 3D view: curves 0");
    s.h.get_by_label("1 contour of plate: curves 0");

    // Use picked contours: one op.update with the part and the curves, one undo step.
    let op = s.shell().job().unwrap()["setups"][0]["operations"][0].clone();
    let want = contour_changes(&op, "plate", &[0]).unwrap();
    assert_eq!(
        want,
        json!({ "geometry": { "part": "plate", "select": { "curves": [0] } } })
    );
    s.click(USE_PICKED_CONTOURS);
    let last = s
        .shell()
        .log()
        .iter()
        .rev()
        .find(|r| r.id == "op.update")
        .unwrap();
    assert_eq!(last.params, json!({ "id": "pocket", "changes": want }));
    assert_eq!(last.error, None);
    assert_eq!(
        s.shell().job().unwrap()["setups"][0]["operations"][0]["geometry"],
        json!({ "part": "plate", "select": { "curves": [0] } })
    );
    // The view reloaded after the edit and kept the pick.
    assert_eq!(
        s.shell().view().selection().contours,
        Some(("plate".into(), vec![0]))
    );
    // Again: nothing changes, nothing is sent.
    let n = s.shell().log().len();
    s.click(USE_PICKED_CONTOURS);
    assert_eq!(s.shell().log().len(), n);
    assert!(s.shell().message().unwrap().lines[0].contains("already cuts curves 0"));

    // Ctrl-click removes it again; Clear picks and a click on empty space empty the selection.
    // (The message under the ribbon moved the canvas: find the contour again.)
    let pos = contour_pos(s.h, "plate", 0);
    s.click_at("3D view", pos, Modifiers::COMMAND);
    assert!(s.shell().view().selection().is_empty());
    s.click_at("3D view", pos, Modifiers::NONE);
    assert!(!s.shell().view().selection().is_empty());
    s.click(CLEAR_PICKS);
    assert!(s.shell().view().selection().is_empty());
    let pos = contour_pos(s.h, "plate", 0);
    s.click_at("3D view", pos, Modifiers::NONE);
    assert!(!s.shell().view().selection().is_empty());
    let corner = s.shell().view().canvas().unwrap().left_bottom() + egui::vec2(4.0, -4.0);
    s.click_at("3D view", corner, Modifiers::NONE);
    assert!(s.shell().view().selection().is_empty());
}

#[test]
fn a_picked_contour_with_no_operation_selected_selects_its_drawing() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    assert_eq!(s.shell().selection(), &Selection::None);
    let pos = contour_pos(s.h, "plate", 0);
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::Part("plate".into()));
    assert_eq!(s.shell().left_tab(), LeftTab::GeometryOps);
    // The inspector says how to use the contours; there is no operation to use them for.
    s.h.get_by_label(
        "Select an operation in the left panel to use these contours as its geometry selection.",
    );
    assert!(s.h.query_by_label(USE_PICKED_CONTOURS).is_none());
}

/// The first cut segment that a click at its middle picks (not a drawing chord beside it).
fn pickable_cut(h: &mut Harness<'_, Shell>) -> (usize, egui::Pos2) {
    let t = h
        .state()
        .view()
        .pick_scene()
        .unwrap()
        .toolpath
        .clone()
        .unwrap();
    for (i, &c) in t.classes.iter().enumerate() {
        if MoveClass::from_byte(c) != Some(MoveClass::Cut) {
            continue;
        }
        let (a, b) = (t.points[i].tip, t.points[i + 1].tip);
        let mid = [0, 1, 2].map(|k| (f64::from(a[k]) + f64::from(b[k])) / 2.0);
        let Some(pos) = h.state().view().screen_pos(mid) else {
            continue;
        };
        if let Some(Picked::Segment(s)) = h.state_mut().view_mut().pick_at(pos)
            && s.index == i
        {
            return (i, pos);
        }
    }
    panic!("no cut segment can be picked");
}

#[test]
fn a_picked_segment_selects_its_operation_and_shows_its_gcode_line() {
    let mut h = pocket();
    h.get_by_label("Calculate all").click();
    h.run();
    let (i, pos) = pickable_cut(&mut h);
    let mut s = Script::new(&mut h);
    s.hover_at("hover", pos);
    assert!(matches!(s.shell().view().hovered(), Some(Picked::Segment(p)) if p.index == i));
    s.click_at("3D view", pos, Modifiers::NONE);
    let seg = s.shell().view().selection().segment.clone().unwrap();
    assert_eq!(seg.index, i);
    assert_eq!(seg.op.as_deref(), Some("pocket"));
    let (file, line) = seg.line.expect("job.run posted the program");
    // Its operation is selected, the G-code tab shows its line, which is a feed or an arc.
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    assert_eq!(s.shell().left_tab(), LeftTab::GeometryOps);
    assert_eq!(s.shell().bottom_tab(), BottomTab::Gcode);
    assert_eq!(s.shell().gcode_line(), (file, Some(line)));
    let files = s.shell().program_files("top");
    let text = files[file].1.lines().nth(line - 1).unwrap();
    assert!(
        ["G1 ", "G2 ", "G3 "].iter().any(|w| text.starts_with(w)),
        "line {line}: {text}"
    );
    s.h.get_by_label(&format!("Picked segment {i} · G-code line {line}"));
    // A class hidden in the legend is not picked.
    s.h.state_mut().view_mut().set_hidden(MoveClass::Cut, true);
    let again = s.h.state_mut().view_mut().pick_at(pos);
    assert!(
        !matches!(&again, Some(Picked::Segment(p)) if p.index == i),
        "{again:?}"
    );
}

/// With playback open, the path run so far is what is drawn and picked: a click moves the
/// playback to that segment's step, and the G-code tab follows its line.
#[test]
fn a_segment_picked_during_playback_moves_the_playback_to_its_step() {
    let mut h = pocket();
    h.get_by_label("Calculate all").click();
    h.run();
    h.get_by_label("Simulate").click();
    h.run();
    let data = h.state().view().playback().unwrap().data.clone();
    let steps = data.steps();
    // A feed segment about a third of the way in, picked where it lies.
    let mut found = None;
    for i in (data.classes.len() / 3)..data.classes.len() {
        if data.classes[i] & 0x0f != pathcraft_engine::sim::seg::FEED {
            continue;
        }
        let (a, b) = (data.points[i].tip, data.points[i + 1].tip);
        let mid = [0, 1, 2].map(|k| (f64::from(a[k]) + f64::from(b[k])) / 2.0);
        let Some(pos) = h.state().view().screen_pos(mid) else {
            continue;
        };
        if let Some(Picked::Segment(s)) = h.state_mut().view_mut().pick_at(pos)
            && s.index == i
        {
            found = Some((s, pos));
            break;
        }
    }
    let (want, pos) = found.expect("a feed segment of the playback path to pick");
    let step = want.step.unwrap();
    assert!(step < steps);
    let mut s = Script::new(&mut h);
    s.click_at("3D view", pos, Modifiers::NONE);
    let p = s.shell().view().playback().unwrap();
    assert_eq!(p.player.position(), step);
    assert!(!p.player.playing());
    let line = s.shell().current_line().unwrap();
    assert_eq!(Some((line.file, line.line)), want.line);
    assert_eq!(s.shell().gcode_line(), (line.file, Some(line.line)));
    // Closing the playback drops the pick that belonged to it.
    assert!(s.shell().view().selection().segment.is_some());
    s.click("Close playback");
    assert!(s.shell().view().selection().segment.is_none());
}

/// Rule 3: no job, a job without a setup, and a scene that does not decode leave nothing to
/// pick; clicks there never panic.
#[test]
fn clicks_where_there_is_nothing_to_pick_never_panic() {
    let mut h = harness_sized(shell_with(MemHost::default()), TALL);
    let mut s = Script::new(&mut h);
    assert_eq!(s.shell().view().canvas(), None);
    s.click_at("3D view", egui::pos2(700.0, 400.0), Modifiers::NONE);
    assert!(s.shell().view().selection().is_empty());
    s.type_into("Job name", "empty");
    s.click("New job");
    assert_eq!(s.shell().view().canvas(), None, "no setup, no canvas");
    s.click_at("3D view", egui::pos2(700.0, 400.0), Modifiers::COMMAND);
    // A scene that does not decode.
    s.h.state_mut()
        .view_mut()
        .load(Ok(json!({ "value": { "frame": "workpiece", "parts": [{ "id": "d", "kind": "drawing", "lines_f32": "", "curve_lines": [3] }] } })));
    assert!(s.shell().view().pick_scene().is_none());
    assert_eq!(
        s.h.state_mut().view_mut().pick_at(egui::pos2(1.0, 1.0)),
        None
    );
    assert_eq!(s.h.state_mut().view_mut().take_click(), None);
}
