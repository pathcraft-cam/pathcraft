//! M2d.1 through the headless harness: *Select geometry* starts the selection mode, a click on
//! a contour adds or removes it, the keyboard does the same, clicks elsewhere do nothing,
//! *Done* puts the choice into the editor's form and its *Apply* sends one command, *Cancel*,
//! Escape and leaving the operation keep the form as it was.

use crate::Selection;
use crate::Shell;
use crate::geometry_mode::CANCEL;
use crate::geometry_mode::DONE;
use crate::geometry_mode::SELECT_GEOMETRY;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::view3d::pick::Picked;
use egui::Key;
use egui::Modifiers;
use serde_json::Value;
use serde_json::json;

/// Two pockets of one drawing of two contours, by curve index: `outer` cuts contour 1 (the
/// rectangle), `inner` contour 2 (the circle).
const NESTED_JOB: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/job.json");
const NESTED_DXF: &[u8] = include_bytes!("../../../corpus/12-nested-pockets/part.dxf");

fn nested_with(job: &[u8]) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/job.json").into(), job.to_vec());
    host.files
        .insert(crate::abs!("/w/part.dxf").into(), NESTED_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

/// The corpus job 12 open, operation `outer` selected.
fn outer() -> Harness<'static, Shell> {
    let mut h = nested_with(NESTED_JOB);
    Script::new(&mut h).click("Operation outer");
    h
}

fn op(h: &Harness<'_, Shell>, i: usize) -> Value {
    h.state().job().unwrap()["setups"][0]["operations"][i].clone()
}

fn chosen(h: &Harness<'_, Shell>) -> Option<Vec<usize>> {
    h.state().geometry_mode().map(|m| m.chosen.clone())
}

/// Clicks contour `curve` of the drawing (found again: the layout may move the canvas).
fn click_contour(s: &mut Script<'_, '_>, curve: usize) {
    let pos = crate::harness::contour_pos(s.shell(), "plate", curve).unwrap();
    s.click_at("click a contour in the 3D view", pos, Modifiers::NONE);
}

/// How many commands ran since log entry `before`, all of them the cut region's read (M2d.2).
fn reads_since(h: &Harness<'_, Shell>, before: usize) -> usize {
    let log = &h.state().log()[before..];
    for r in log {
        assert_eq!(r.id, crate::actions::CUT_REGION, "{:?}", r.params);
    }
    log.len()
}

fn edits(h: &Harness<'_, Shell>) -> Vec<(String, Value)> {
    let ids = ["job.edit", "op.update", "op.add"];
    h.state()
        .log()
        .iter()
        .filter(|r| ids.contains(&r.id.as_str()))
        .map(|r| (r.id.clone(), r.params.clone()))
        .collect()
}

#[test]
fn the_editor_shows_what_is_chosen_and_select_geometry_starts_the_mode() {
    let mut h = outer();
    // A summary, never a typed list; the button beside it.
    h.get_by_label("1 contour: 1");
    assert!(
        h.query_by_role_and_label(egui::accesskit::Role::TextInput, "Contours")
            .is_none()
    );
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let m = s.shell().geometry_mode().cloned().unwrap();
    assert_eq!(
        (m.form.as_str(), m.part.as_str(), m.count),
        ("op:outer", "plate", 2)
    );
    assert_eq!(m.chosen, [0]);
    // The banner names the mode and the operation; the view draws and picks the contours.
    s.h.get_by_label("Choose the geometry of outer");
    // A pocket uses contours alone: no chip, the banner says what a click adds (M2c.12).
    s.h.get_by_label("Click contours to add or remove them");
    s.h.get_by_label("1 of 2 contours of plate chosen");
    s.h.get_by_label(DONE);
    s.h.get_by_label(CANCEL);
    let c = s.shell().view().choosing().cloned().unwrap();
    assert_eq!((c.part.as_str(), c.chosen.as_slice()), ("plate", &[0][..]));
    // The editor's button waits while the mode is on.
    assert!(
        s.h.get_by_label(SELECT_GEOMETRY)
            .accesskit_node()
            .is_disabled()
    );
    assert_eq!(
        reads_since(s.h, before),
        1,
        "the mode runs no command but the cut region's read"
    );
}

#[test]
fn a_click_adds_or_removes_a_contour_and_clicks_elsewhere_do_nothing() {
    let mut h = outer();
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    // Hovering a contour highlights it.
    let pos = crate::harness::contour_pos(s.shell(), "plate", 1).unwrap();
    s.hover_at("hover", pos);
    assert_eq!(
        s.shell().view().hovered(),
        Some(&Picked::Contour {
            part: "plate".into(),
            curve: 1
        })
    );
    click_contour(&mut s, 1);
    assert_eq!(chosen(s.h), Some(vec![0, 1]));
    click_contour(&mut s, 0);
    assert_eq!(chosen(s.h), Some(vec![1]));
    s.h.get_by_label("1 of 2 contours of plate chosen");
    // Empty space (M2c.11's deselecting click) does nothing: the mode stays, so does the
    // operation; a Ctrl-click is no different.
    let empty = crate::harness::empty_view_pos(s.shell()).unwrap();
    s.click_at("click beside the contours", empty, Modifiers::NONE);
    s.click_at("ctrl-click beside the contours", empty, Modifiers::COMMAND);
    assert_eq!(chosen(s.h), Some(vec![1]));
    assert_eq!(s.shell().selection(), &Selection::Op("outer".into()));
    // The view's own picks are untouched, and nothing was sent: the cut region was read
    // when the mode started and after each change (M2d.2).
    assert!(s.shell().view().selection().is_empty());
    assert_eq!(reads_since(s.h, before), 3);
}

#[test]
fn the_keyboard_moves_through_the_contours_and_adds_or_removes_them() {
    let mut h = outer();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    let current = |s: &Script<'_, '_>| s.shell().geometry_mode().unwrap().current;
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(0));
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(1));
    assert_eq!(s.shell().view().choosing().unwrap().current, Some(1));
    // Around the end, both ways.
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(0));
    s.key("previous contour", Modifiers::NONE, Key::ArrowUp);
    assert_eq!(current(&s), Some(1));
    s.key("add it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), Some(vec![0, 1]));
    s.key("previous contour", Modifiers::NONE, Key::ArrowUp);
    s.key("remove it", Modifiers::NONE, Key::Enter);
    assert_eq!(chosen(s.h), Some(vec![1]));
    // Space did not start a playback, nor Enter apply the editor.
    assert!(s.shell().view().playback().is_none());
    assert!(edits(s.h).is_empty());
    // The keys are said in the banner's tooltip.
    assert!(crate::geometry_mode::KEYS.contains("Up and Down"));
    assert!(crate::geometry_mode::KEYS.contains("Space or Enter"));
    // Escape cancels.
    s.key("cancel", Modifiers::NONE, Key::Escape);
    assert!(s.shell().geometry_mode().is_none());
    assert!(s.shell().view().choosing().is_none());
    assert!(!unsaved(s.h));
}

#[test]
fn done_marks_the_editor_changed_and_apply_sends_one_command() {
    let mut h = outer();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_contour(&mut s, 1);
    click_contour(&mut s, 0);
    s.click(DONE);
    // In the form, not sent: the footer says so, the contours' summary is marked as changed
    // (M2d.5) and shows the choice.
    assert!(s.shell().geometry_mode().is_none());
    assert!(unsaved(s.h));
    assert!(
        contours_marked(s.h),
        "the contours' summary is not marked as changed"
    );
    s.h.get_by_label("1 contour: 2");
    assert!(edits(s.h).is_empty());
    assert_eq!(op(s.h, 0)["geometry"]["select"], json!({ "curves": [0] }));
    // Apply: one op.update with the new selection, one undo step.
    s.click("Apply operation");
    assert_eq!(
        edits(s.h),
        [(
            "op.update".to_owned(),
            json!({ "id": "outer", "changes": { "geometry": { "select": { "curves": [1] } } } })
        )]
    );
    assert_eq!(op(s.h, 0)["geometry"]["select"], json!({ "curves": [1] }));
    s.click("Undo");
    assert_eq!(op(s.h, 0)["geometry"]["select"], json!({ "curves": [0] }));
}

#[test]
fn all_of_the_part_starts_with_every_contour_and_the_same_choice_changes_nothing() {
    let mut h = outer();
    let mut s = Script::new(&mut h);
    // Every contour chosen from Contours stays a list of them.
    crate::harness::choose_contours(&mut s, "plate", &[0, 1]).unwrap();
    s.h.get_by_label("2 contours: 1, 2");
    s.choose("Selection", "All of the part");
    s.click("Apply operation");
    assert_eq!(
        edits(s.h),
        [(
            "op.update".to_owned(),
            json!({ "id": "outer", "changes": { "geometry": { "select": "all" } } })
        )]
    );
    // All of the part starts with every contour; Done on the same choice changes nothing.
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(vec![0, 1]));
    click_contour(&mut s, 0);
    click_contour(&mut s, 0);
    s.click(DONE);
    assert!(!unsaved(s.h));
    // One removed: the other as Contours.
    crate::harness::choose_contours(&mut s, "plate", &[1]).unwrap();
    s.h.get_by_label("1 contour: 2");
    s.click("Reset all: operation");
    // Done waits for at least one contour.
    s.click(SELECT_GEOMETRY);
    click_contour(&mut s, 0);
    click_contour(&mut s, 1);
    assert_eq!(chosen(s.h), Some(vec![]));
    assert!(s.h.get_by_label(DONE).accesskit_node().is_disabled());
    s.click(CANCEL);
    assert!(!unsaved(s.h));
}

#[test]
fn cancel_keeps_what_the_operation_chose() {
    let mut h = outer();
    let mut s = Script::new(&mut h);
    s.click(SELECT_GEOMETRY);
    click_contour(&mut s, 1);
    s.click(CANCEL);
    assert!(s.shell().geometry_mode().is_none());
    assert!(!unsaved(s.h));
    s.h.get_by_label("1 contour: 1");
    // The next mode starts from the form again.
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(vec![0]));
}

#[test]
fn leaving_the_operation_ends_the_mode_as_cancel() {
    let mut h = outer();
    let mut s = Script::new(&mut h);
    // Another node of the job tree.
    s.click(SELECT_GEOMETRY);
    click_contour(&mut s, 1);
    s.click("Operation inner");
    assert!(s.shell().geometry_mode().is_none());
    assert!(s.shell().view().choosing().is_none());
    assert!(!unsaved(s.h));
    // The editor's Cancel.
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(vec![1]));
    s.click("Reset all: operation");
    assert!(s.shell().geometry_mode().is_none());
    // An edit of the operation (its values loaded again) ends it too.
    s.click(SELECT_GEOMETRY);
    s.type_into("Cut feed (mm/min)", "900");
    s.click("Apply operation");
    assert!(s.shell().geometry_mode().is_none());
    assert!(
        edits(s.h)
            .iter()
            .all(|(_, p)| p["changes"].get("geometry").is_none())
    );
}

#[test]
fn a_new_operations_contours_are_chosen_the_same_way() {
    let mut h = nested_with(NESTED_JOB);
    let mut s = Script::new(&mut h);
    s.click("Toolpaths");
    s.click("Add drill");
    for (label, text) in [
        ("Operation name", "holes"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "300"),
        ("Plunge feed (mm/min)", "200"),
        ("Bottom (mm)", "-15"),
    ] {
        s.type_into(label, text);
    }
    s.click(SELECT_GEOMETRY);
    s.h.get_by_label("Choose the geometry of the new drill");
    // All of the part: both chosen; the circle alone is kept.
    assert_eq!(chosen(s.h), Some(vec![0, 1]));
    click_contour(&mut s, 0);
    s.click(DONE);
    s.h.get_by_label("1 contour: 2");
    s.click("Add the operation");
    let added = op(s.h, 2);
    assert_eq!(added["id"], "holes", "{:?}", s.shell().problem_lines());
    assert_eq!(added["geometry"]["select"], json!({ "curves": [1] }));
    assert_eq!(edits(s.h).len(), 1);
}

#[test]
fn a_job_files_regions_are_shown_and_replaced_by_the_contours_chosen() {
    let mut job: Value = serde_json::from_slice(NESTED_JOB).unwrap();
    job["setups"][0]["operations"][0]["geometry"]["select"] = json!({ "regions": [0] });
    let mut h = nested_with(&serde_json::to_vec(&job).unwrap());
    let mut s = Script::new(&mut h);
    s.click("Operation outer");
    s.h.get_by_label("1 region: 1");
    s.click(SELECT_GEOMETRY);
    assert_eq!(chosen(s.h), Some(vec![]));
    s.h.get_by_label("0 of 2 contours of plate chosen; they replace 1 region: 1");
    click_contour(&mut s, 1);
    s.click(DONE);
    s.click("Apply operation");
    assert_eq!(op(s.h, 0)["geometry"]["select"], json!({ "curves": [1] }));
    // A selection the operation has not got is not offered: no Regions to choose now.
    s.choose("Selection", "Contours");
    assert!(s.h.query_by_label("Regions").is_none());
}

#[test]
fn the_summary_lists_a_few_and_counts_many() {
    use crate::labels::chosen_summary;
    assert_eq!(chosen_summary("", "contour", "contours"), "No contours");
    assert_eq!(chosen_summary("3", "contour", "contours"), "1 contour: 3");
    assert_eq!(
        chosen_summary("1, 2, 5", "contour", "contours"),
        "3 contours: 1, 2, 5"
    );
    let many: Vec<String> = (1..=24).map(|i| i.to_string()).collect();
    assert_eq!(
        chosen_summary(&many.join(", "), "contour", "contours"),
        "24 contours"
    );
    // A list a job file gives that does not read is shown as it is, never a panic.
    assert_eq!(
        chosen_summary("1, 2.5, -1", "region", "regions"),
        "Regions: 1, 2.5, -1"
    );
}

/// The mode's own state, without a window: toggling ignores contours the drawing has not got,
/// the keyboard goes around, and a drawing without contours has no current one.
#[test]
fn the_mode_state_stays_within_the_drawing() {
    let mut m = crate::geometry_mode::GeometryMode {
        form: "op:x".into(),
        op: "x".into(),
        source: json!({}),
        part: "p".into(),
        count: 3,
        faces: None,
        start: vec![],
        chosen: vec![],
        current: None,
        replaces: None,
        from_all: false,
        usable: crate::view3d::filter::usable_by("pocket"),
        kinds: crate::view3d::filter::usable_by("pocket"),
        edges: false,
        banner: None,
        asked: None,
        region_note: None,
        picking: crate::view3d::groups::Picking::Faces,
        refused: None,
        past: None,
    };
    m.toggle(7);
    m.toggle(usize::MAX);
    assert!(m.chosen.is_empty());
    m.toggle(2);
    m.toggle(0);
    assert_eq!(m.chosen, [0, 2]);
    let any = |_| true;
    m.step(false, any);
    assert_eq!(m.current, Some(2));
    m.step(true, any);
    assert_eq!(m.current, Some(0));
    // Contours `allowed` refuses are stepped over, both ways and around the end.
    let odd = |c: usize| c % 2 == 1;
    m.step(true, odd);
    assert_eq!(m.current, Some(1));
    m.step(false, odd);
    assert_eq!(m.current, Some(1), "around the end to the only odd one");
    m.step(true, |_| false);
    assert_eq!(m.current, None);
    m.count = 0;
    m.step(true, any);
    assert_eq!(m.current, None);
}

/// The banner keeps the corner triad in view and stays inside the canvas at every window size
/// the layout tests use (800 × 600 to 1920 × 1080).
#[test]
fn the_banner_leaves_the_corner_triad_free() {
    for size in [[800.0, 600.0], [1280.0, 800.0], [1920.0, 1080.0]] {
        let mut host = MemHost::default();
        host.files
            .insert(crate::abs!("/w/job.json").into(), NESTED_JOB.to_vec());
        host.files
            .insert(crate::abs!("/w/part.dxf").into(), NESTED_DXF.to_vec());
        let mut h = harness_sized(shell_with(host), size);
        h.state_mut()
            .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
            .unwrap();
        h.state_mut().refresh();
        h.run();
        let mut s = Script::new(&mut h);
        s.click("Operation outer");
        s.click(SELECT_GEOMETRY);
        let canvas = s.shell().view().canvas().unwrap();
        let banner = s.shell().geometry_mode().unwrap().banner.unwrap();
        let triad = crate::view3d::triad_rect(canvas);
        assert!(s.shell().view().corner_triad().is_some(), "{size:?}");
        assert!(
            !banner.intersects(triad),
            "{size:?}: {banner:?} over {triad:?}"
        );
        assert!(
            canvas.contains_rect(banner),
            "{size:?}: {banner:?} in {canvas:?}"
        );
        s.h.get_by_label(DONE);
    }
}

/// Whether the operation editor's footer says it has unsaved changes (M2d.5: the footer is the
/// one place for the editor's state).
fn unsaved(h: &Harness<'_, Shell>) -> bool {
    h.query_by_label(crate::editors::UNSAVED).is_some()
}

/// Whether the geometry's contours summary ("1 contour: 2") carries the change mark of M2d.5.
fn contours_marked(h: &Harness<'_, Shell>) -> bool {
    use crate::harness::egui_kittest::kittest::by;
    h.query_all(by().predicate(|n| {
        n.description()
            .is_some_and(|d| d.starts_with(crate::form::CHANGED) && d.contains("contour"))
    }))
    .next()
    .is_some()
}
