//! M2g.6 through the headless harness: the selection shown on the body. A part selected in
//! the job tree or picked in the 3D view is one selection: its body is tinted and outlined in
//! the view, its row selected in the tree, and the hovered part is tinted lighter. An
//! operation selected in the tree has its toolpath tinted. The view's own picks follow the
//! selection, and the selection filter still governs picking alone.

use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::selection::CLEAR_PICKS;
use crate::view3d::ViewState;
use crate::view3d::filter::PickKind;
use crate::view3d::pick::Picked;
use egui::Modifiers;
use egui::accesskit::Toggled;
use serde_json::json;

/// Corpus job `job` open with its part file `part`, laid out tall.
fn open(job: &[u8], part: (&str, &[u8])) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert("/w/job.json".into(), job.to_vec());
    host.files.insert(format!("/w/{}", part.0), part.1.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": "/w/job.json" }))
        .unwrap();
    h.state_mut().refresh();
    h.run();
    h
}

/// Corpus 01: one solid, a 100 × 60 × 20 mm block.
fn block() -> Harness<'static, Shell> {
    open(
        include_bytes!("../../../corpus/01-block/job.json"),
        (
            "part.stl",
            include_bytes!("../../../corpus/01-block/part.stl"),
        ),
    )
}

/// Corpus 07: a drawing and a pocket.
fn pocket() -> Harness<'static, Shell> {
    open(
        include_bytes!("../../../corpus/07-pocket-rect/job.json"),
        (
            "part.dxf",
            include_bytes!("../../../corpus/07-pocket-rect/part.dxf"),
        ),
    )
}

/// The loaded scene's mesh vertex count: the block's run is all of them.
fn mesh_vertices(shell: &Shell) -> u32 {
    match shell.view().state() {
        ViewState::Ready(l) => l.buffers.mesh_vertices,
        _ => panic!("no scene"),
    }
}

fn row_selected(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
}

/// A point on the block's top face.
fn on_block(shell: &Shell) -> egui::Pos2 {
    shell.view().screen_pos([50.0, 30.0, 20.0]).unwrap()
}

#[test]
fn a_part_selected_in_the_job_tree_is_tinted_and_outlined_in_the_view() {
    let mut h = block();
    let n = mesh_vertices(h.state());
    assert!(n > 0);
    assert_eq!(h.state().view().highlight_ranges(), ([0, 0], [0, 0], 0));
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    s.click("Part block");
    assert_eq!(s.shell().selection(), &Selection::Part("block".into()));
    // The view's selection is the tree's: the block's body is tinted.
    assert_eq!(s.shell().view().selection().part.as_deref(), Some("block"));
    assert_eq!(s.shell().view().highlight_ranges().0, [0, n]);
    // Outlined by its silhouette, not its box: from the default view, a box shows three faces
    // whose outline is a hexagon of its edges.
    let outline = s.shell().view().outline().to_vec();
    assert_eq!(outline.len(), 6, "{outline:?}");
    // Its corners are the box's (the scene is in the setup's frame, the stock top at z 0):
    // every coordinate at the box's minimum or maximum, 100 × 60 × 20 apart.
    let pts: Vec<[f64; 3]> = outline.iter().flatten().copied().collect();
    let lo = [0, 1, 2].map(|k| pts.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min));
    let hi = [0, 1, 2].map(|k| pts.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max));
    assert_eq!([0, 1, 2].map(|k| hi[k] - lo[k]), [100.0, 60.0, 20.0]);
    let corner = |p: [f64; 3]| (0..3).all(|k| p[k] == lo[k] || p[k] == hi[k]);
    assert!(outline.iter().flatten().all(|&p| corner(p)), "{outline:?}");
    // The inspector's picks list only the view's own picks; selecting runs nothing.
    assert!(s.h.query_by_label("Picked in the 3D view").is_none());
    assert_eq!(s.shell().log().len(), before);
    // Turning the camera a quarter turn outlines it again from there.
    s.h.state_mut().view_mut().camera_mut().orbit(180.0, 0.0);
    s.h.run();
    assert_ne!(s.shell().view().outline(), outline.as_slice());
    // Selecting the machine in the tree clears the view's selection.
    s.click("Machine of the job");
    assert_eq!(s.shell().view().selection().part, None);
    assert_eq!(s.shell().view().highlight_ranges(), ([0, 0], [0, 0], 0));
    assert!(s.shell().view().outline().is_empty());
}

#[test]
fn a_part_picked_in_the_view_is_selected_in_the_tree_and_the_hovered_one_is_lighter() {
    let mut h = block();
    let n = mesh_vertices(h.state());
    let mut s = Script::new(&mut h);
    // Hovering tints it lighter; nothing is selected.
    let pos = on_block(s.shell());
    s.hover_at("hover", pos);
    assert_eq!(
        s.shell().view().hovered(),
        Some(&Picked::Part { id: "block".into() })
    );
    assert_eq!(s.shell().view().highlight_ranges(), ([0, 0], [0, n], 0));
    assert!(!row_selected(s.h, "Part block"));
    // A click selects it in the view and the tree; hovered and selected, it is drawn
    // selected.
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::Part("block".into()));
    assert!(row_selected(s.h, "Part block"));
    let pos = on_block(s.shell());
    s.hover_at("hover", pos);
    assert_eq!(s.shell().view().highlight_ranges(), ([0, n], [0, 0], 0));
    assert!(!s.shell().view().outline().is_empty());
    // Empty space selects nothing, in both.
    let corner = s.shell().view().canvas().unwrap().left_bottom() + egui::vec2(4.0, -4.0);
    s.click_at("3D view", corner, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::None);
    assert!(!row_selected(s.h, "Part block"));
    assert_eq!(s.shell().view().selection().part, None);
    assert_eq!(s.shell().view().highlight_ranges().0, [0, 0]);
}

/// The selection filter (M2c.12) governs what a click and the hover pick, not what the job
/// tree selects: a part selected there is tinted with parts filtered out, and a click on it
/// then picks nothing.
#[test]
fn the_selection_filter_keeps_to_picking() {
    let mut h = block();
    let n = mesh_vertices(h.state());
    h.state_mut()
        .view_mut()
        .set_pick_kind(PickKind::Part, false);
    h.run();
    let mut s = Script::new(&mut h);
    let pos = on_block(s.shell());
    s.hover_at("hover", pos);
    assert_eq!(s.shell().view().hovered(), None);
    assert_eq!(s.shell().view().highlight_ranges(), ([0, 0], [0, 0], 0));
    s.click("Part block");
    assert_eq!(s.shell().view().highlight_ranges().0, [0, n]);
    // A click on the block is a click on empty space: nothing is selected.
    let pos = on_block(s.shell());
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::None);
    assert_eq!(s.shell().view().highlight_ranges().0, [0, 0]);
}

#[test]
fn an_operation_selected_in_the_tree_tints_its_toolpath_and_keeps_its_picks() {
    let mut h = pocket();
    h.get_by_label("Calculate all").click();
    h.run();
    let slot = h
        .state()
        .view()
        .operations()
        .iter()
        .position(|o| o.op == "pocket")
        .map(|i| i as u32 + 1)
        .expect("the pocket's toolpath");
    let (_, pos) =
        crate::harness::pickable_segment(&mut h, pathcraft_engine::preview::MoveClass::Cut)
            .expect("a cut segment to pick");
    let mut s = Script::new(&mut h);
    s.click("Operation pocket");
    assert_eq!(s.shell().view().selected_op(), Some("pocket"));
    assert_eq!(s.shell().view().highlight_ranges().2, slot);
    // A segment picked in the view is the operation's; selecting the drawing in the tree
    // ends both, and the toolpath is no longer tinted.
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::Op("pocket".into()));
    assert!(s.shell().view().selection().segment.is_some());
    assert_eq!(s.shell().view().highlight_ranges().2, slot);
    s.click("Part plate");
    assert_eq!(s.shell().view().selected_op(), None);
    assert_eq!(s.shell().view().highlight_ranges().2, 0);
    assert!(s.shell().view().selection().segment.is_none());
    assert_eq!(s.shell().view().selection().part.as_deref(), Some("plate"));
}

/// Contours picked with no operation selected select their drawing; *Clear picks* empties the
/// picks and leaves the drawing selected in the tree and the view.
#[test]
fn clear_picks_keeps_the_selected_part() {
    let mut h = pocket();
    let pos = crate::harness::contour_pos(h.state(), "plate", 0).unwrap();
    let mut s = Script::new(&mut h);
    s.click_at("3D view", pos, Modifiers::NONE);
    assert_eq!(s.shell().selection(), &Selection::Part("plate".into()));
    assert!(s.shell().view().selection().contours.is_some());
    assert_eq!(s.shell().view().selection().part.as_deref(), Some("plate"));
    s.click(CLEAR_PICKS);
    assert!(s.shell().view().selection().contours.is_none());
    assert_eq!(s.shell().selection(), &Selection::Part("plate".into()));
    assert_eq!(s.shell().view().selection().part.as_deref(), Some("plate"));
    assert!(row_selected(s.h, "Part plate"));
}

/// The view's picks follow a change of the shell's selection: a segment of another operation,
/// an instance of another part, and contours of another part with no operation selected go;
/// a part whose instance is picked is not tinted itself.
#[test]
fn the_view_picks_follow_the_shells_selection() {
    use crate::view3d::View3d;
    use crate::view3d::pick::SegmentPick;
    let mut v = View3d::new();
    let seg = SegmentPick {
        index: 3,
        class: None,
        rapid: false,
        op: Some("a".into()),
        line: None,
        file: None,
        step: None,
        from: [0.0; 3],
        to: [1.0; 3],
    };
    v.click(Some(Picked::Segment(seg)), false);
    v.follow_selection(None, Some("a"));
    assert!(v.selection().segment.is_some());
    assert_eq!(v.selected_op(), Some("a"));
    // The same selection again keeps it; another operation ends it.
    v.follow_selection(None, Some("a"));
    assert!(v.selection().segment.is_some());
    v.follow_selection(None, Some("b"));
    assert!(v.selection().segment.is_none());

    // Contours stay while an operation is selected, and for their own part.
    let contour = |curve| Picked::Contour {
        part: "plate".into(),
        curve,
    };
    v.click(Some(contour(0)), false);
    v.follow_selection(None, Some("c"));
    assert!(v.selection().contours.is_some());
    v.follow_selection(Some("plate"), None);
    assert!(v.selection().contours.is_some());
    assert_eq!(v.selection().part.as_deref(), Some("plate"));
    v.follow_selection(Some("other"), None);
    assert!(v.selection().contours.is_none());
    assert_eq!(v.selection().part.as_deref(), Some("other"));

    // A picked instance shows its part by its box: the part's body is not tinted.
    v.click(
        Some(Picked::Instance {
            part: "other".into(),
            instance: "n2".into(),
        }),
        false,
    );
    v.follow_selection(Some("other"), None);
    assert_eq!(v.selection().instance, Some(("other".into(), "n2".into())));
    assert_eq!(v.selection().part, None);
    v.follow_selection(Some("plate"), None);
    assert_eq!(v.selection().instance, None);
    assert_eq!(v.selection().part.as_deref(), Some("plate"));
    // Nothing selected: nothing in the view.
    v.follow_selection(None, None);
    assert!(v.selection().is_empty());
    assert_eq!(v.selected_op(), None);
}
