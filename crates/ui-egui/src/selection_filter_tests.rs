//! M2c.12 through the headless harness: the 3D view's selection filter button and its
//! popover, the mark of a filter that is not everything, each kind on and off for the hover
//! highlight and the click, and the filter narrowed to what an operation can use while its
//! geometry is chosen (M2d.1), restored however the choosing ends.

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
use crate::view3d::FILTER;
use crate::view3d::filter::PickKind;
use crate::view3d::filter::PickKinds;
use crate::view3d::pick::Picked;
use egui::Key;
use egui::Modifiers;
use egui::accesskit::Toggled;
use pathcraft_engine::preview::MoveClass;
use serde_json::json;

const PART: PickKind = PickKind::Part;
const CONTOUR: PickKind = PickKind::Contour;
const SEGMENT: PickKind = PickKind::Segment;

/// Corpus job `dir` open (its part file `part`), laid out tall.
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

fn pocket() -> Harness<'static, Shell> {
    open(
        include_bytes!("../../../corpus/07-pocket-rect/job.json"),
        (
            "part.dxf",
            include_bytes!("../../../corpus/07-pocket-rect/part.dxf"),
        ),
    )
}

fn block() -> Harness<'static, Shell> {
    open(
        include_bytes!("../../../corpus/01-block/job.json"),
        (
            "part.stl",
            include_bytes!("../../../corpus/01-block/part.stl"),
        ),
    )
}

fn kinds(h: &Harness<'_, Shell>) -> PickKinds {
    h.state().view().selection_filter().kinds()
}

/// Whether the checkbox of `kind` is ticked, and enabled.
fn checkbox(h: &Harness<'_, Shell>, kind: PickKind) -> (bool, bool) {
    let n = h.get_by_label(kind.name());
    let node = n.accesskit_node();
    (node.toggled() == Some(Toggled::True), !node.is_disabled())
}

/// The filter button's accessibility description.
fn description(h: &Harness<'_, Shell>) -> String {
    h.get_by_label(FILTER)
        .accesskit_node()
        .description()
        .unwrap_or_default()
        .to_owned()
}

/// Opens the popover (when it is closed) and clicks the checkbox of `kind`.
fn toggle(s: &mut Script<'_, '_>, kind: PickKind) {
    if s.h.query_by_label(kind.name()).is_none() {
        s.click(FILTER);
    }
    s.click(kind.name());
}

/// Hovers `pos` and clicks there; what the hover showed and what the click selected (the
/// view's selection for a plain click), after the popover is closed by a click beside it.
fn hover_and_click(s: &mut Script<'_, '_>, pos: egui::Pos2) -> (Option<Picked>, bool) {
    s.hover_at("hover", pos);
    let hovered = s.shell().view().hovered().cloned();
    s.click_at("3D view", pos, Modifiers::NONE);
    (hovered, !s.shell().view().selection().is_empty())
}

#[test]
fn the_button_opens_a_popover_with_a_checkbox_per_kind_and_runs_nothing() {
    let mut h = pocket();
    let before = h.state().log().len();
    let mut s = Script::new(&mut h);
    // The button sits in the canvas's top right corner.
    let canvas = s.shell().view().canvas().unwrap();
    let button = s.h.get_by_label(FILTER).rect();
    assert!(canvas.contains_rect(button));
    assert!(button.center().x > canvas.center().x && button.center().y < canvas.center().y);
    assert!(s.h.query_by_label(PART.name()).is_none(), "closed at first");
    s.click(FILTER);
    for k in PickKind::ALL {
        assert_eq!(checkbox(s.h, k), (true, true), "{k:?}");
    }
    // Ticking stays in the popover; a second click on the button closes it.
    s.click(CONTOUR.name());
    assert_eq!(checkbox(s.h, CONTOUR), (false, true));
    assert_eq!(kinds(s.h), PickKinds::all().with(CONTOUR, false));
    s.click(CONTOUR.name());
    assert_eq!(kinds(s.h), PickKinds::all());
    s.click(FILTER);
    assert!(s.h.query_by_label(PART.name()).is_none());
    assert_eq!(s.shell().log().len(), before, "the filter runs no command");
}

#[test]
fn the_button_marks_a_filter_that_is_not_everything() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    assert!(!s.shell().view().selection_filter().is_filtering());
    assert_eq!(
        description(s.h),
        "Selection filter: a click picks everything (parts, drawing contours and toolpath \
         segments)"
    );
    toggle(&mut s, PART);
    assert!(s.shell().view().selection_filter().is_filtering());
    assert_eq!(
        description(s.h),
        "Selection filter on: a click picks only drawing contours and toolpath segments"
    );
    toggle(&mut s, PART);
    assert!(!s.shell().view().selection_filter().is_filtering());
    assert!(description(s.h).contains("everything"));
}

#[test]
fn contours_are_hovered_and_clicked_only_while_they_are_on() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    let contour = Some(Picked::Contour {
        part: "plate".into(),
        curve: 0,
    });
    let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (contour.clone(), true));
    s.click(crate::selection::CLEAR_PICKS);
    toggle(&mut s, CONTOUR);
    let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (None, false));
    toggle(&mut s, CONTOUR);
    let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (contour, true));
}

#[test]
fn segments_are_hovered_and_clicked_only_while_they_are_on() {
    let mut h = pocket();
    h.get_by_label("Calculate all").click();
    h.run();
    let (i, pos) = crate::harness::pickable_segment(&mut h, MoveClass::Cut).unwrap();
    let mut s = Script::new(&mut h);
    let (hovered, clicked) = hover_and_click(&mut s, pos);
    assert!(matches!(hovered, Some(Picked::Segment(p)) if p.index == i));
    assert!(clicked);
    toggle(&mut s, SEGMENT);
    let (hovered, clicked) = hover_and_click(&mut s, pos);
    assert!(!matches!(hovered, Some(Picked::Segment(_))), "{hovered:?}");
    assert!(s.shell().view().selection().segment.is_none(), "{clicked}");
    toggle(&mut s, SEGMENT);
    let (hovered, _) = hover_and_click(&mut s, pos);
    assert!(matches!(hovered, Some(Picked::Segment(p)) if p.index == i));
    assert!(s.shell().view().selection().segment.is_some());
}

#[test]
fn parts_are_hovered_and_clicked_only_while_they_are_on() {
    let mut h = block();
    let mut s = Script::new(&mut h);
    let block = Some(Picked::Part { id: "block".into() });
    let pos = s.shell().view().screen_pos([50.0, 30.0, 20.0]).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (block.clone(), true));
    toggle(&mut s, PART);
    let pos = s.shell().view().screen_pos([50.0, 30.0, 20.0]).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (None, false));
    toggle(&mut s, PART);
    let pos = s.shell().view().screen_pos([50.0, 30.0, 20.0]).unwrap();
    assert_eq!(hover_and_click(&mut s, pos), (block, true));
}

/// Choosing a profile's, a pocket's and a drill's geometry: the filter keeps to contours, the
/// other kinds greyed out and refused, the user free among the usable ones; Done restores the
/// filter from before.
#[test]
fn choosing_keeps_the_filter_to_what_the_operation_can_use() {
    let corpus: [(&[u8], &[u8], &str); 3] = [
        (
            include_bytes!("../../../corpus/06-profile-plate/job.json"),
            include_bytes!("../../../corpus/06-profile-plate/part.dxf"),
            "profile",
        ),
        (
            include_bytes!("../../../corpus/07-pocket-rect/job.json"),
            include_bytes!("../../../corpus/07-pocket-rect/part.dxf"),
            "pocket",
        ),
        (
            include_bytes!("../../../corpus/09-drill-grid/job.json"),
            include_bytes!("../../../corpus/09-drill-grid/part.dxf"),
            "drill",
        ),
    ];
    let contours = PickKinds::of(&[CONTOUR]);
    for (job, dxf, op) in corpus {
        let mut h = open(job, ("part.dxf", dxf));
        let mut s = Script::new(&mut h);
        // Segments off before: kept for afterwards.
        toggle(&mut s, SEGMENT);
        let before = kinds(s.h);
        s.click(&format!("Operation {op}"));
        s.click(SELECT_GEOMETRY);
        assert_eq!(kinds(s.h), contours, "{op}");
        s.click(FILTER);
        assert_eq!(checkbox(s.h, PART), (false, false), "{op}");
        assert_eq!(checkbox(s.h, CONTOUR), (true, true), "{op}");
        assert_eq!(checkbox(s.h, SEGMENT), (false, false), "{op}");
        // The greyed-out ones say why and cannot be switched on.
        let why =
            s.h.get_by_label(PART.name())
                .accesskit_node()
                .description()
                .unwrap_or_default()
                .to_owned();
        assert_eq!(
            why,
            format!(
                "{op} cannot use parts: while its geometry is chosen, only drawing contours \
                 can be picked"
            )
        );
        s.click(PART.name());
        s.click(SEGMENT.name());
        assert_eq!(kinds(s.h), contours, "{op}");
        assert!(!s.shell().view().selection_filter().is_filtering());
        // Contours off: the button is marked, a click on a contour does nothing.
        s.click(CONTOUR.name());
        assert!(kinds(s.h).is_empty());
        assert!(s.shell().view().selection_filter().is_filtering());
        let start = s.shell().geometry_mode().unwrap().chosen.clone();
        let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
        s.click_at("3D view", pos, Modifiers::NONE);
        s.hover_at("hover", pos);
        assert_eq!(s.shell().view().hovered(), None, "{op}");
        assert_eq!(s.shell().geometry_mode().unwrap().chosen, start, "{op}");
        // On again: the click adds or removes the contour.
        toggle(&mut s, CONTOUR);
        let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
        s.click_at("3D view", pos, Modifiers::NONE);
        assert_ne!(s.shell().geometry_mode().unwrap().chosen, start, "{op}");
        s.click_at("3D view", pos, Modifiers::NONE);
        s.click(DONE);
        assert!(s.shell().geometry_mode().is_none());
        assert_eq!(kinds(s.h), before, "{op}: the filter from before");
        assert!(!s.shell().view().selection_filter().is_narrowed());
    }
}

/// A filter without contours when the mode starts: they are switched on, so a click always
/// does something; the filter from before (without them) comes back.
#[test]
fn a_filter_without_contours_switches_them_on_while_choosing() {
    let mut h = pocket();
    let mut s = Script::new(&mut h);
    toggle(&mut s, CONTOUR);
    s.click("Operation pocket");
    s.click(SELECT_GEOMETRY);
    assert_eq!(kinds(s.h), PickKinds::of(&[CONTOUR]));
    s.click(CANCEL);
    assert_eq!(kinds(s.h), PickKinds::all().with(CONTOUR, false));
}

/// Every way out of the mode restores the filter from before: Done, Cancel, Escape, the
/// editor's Reset all, the bin on the operation's row, another item selected.
#[test]
fn every_way_of_leaving_the_choosing_restores_the_filter() {
    type Leave = fn(&mut Script<'_, '_>);
    let ways: [(&str, Leave); 6] = [
        ("Done", |s| s.click(DONE)),
        ("Cancel", |s| s.click(CANCEL)),
        ("Escape", |s| s.key("Escape", Modifiers::NONE, Key::Escape)),
        ("the editor's Reset all", |s| {
            s.click("Reset all: operation")
        }),
        ("the bin", |s| s.click("Remove operation pocket")),
        ("another item", |s| s.click("Part plate")),
    ];
    for (way, leave) in ways {
        let mut h = pocket();
        let mut s = Script::new(&mut h);
        toggle(&mut s, PART);
        let before = kinds(s.h);
        s.click("Operation pocket");
        s.click(SELECT_GEOMETRY);
        assert!(s.shell().view().selection_filter().is_narrowed(), "{way}");
        leave(&mut s);
        assert!(s.shell().geometry_mode().is_none(), "{way}");
        assert!(!s.shell().view().selection_filter().is_narrowed(), "{way}");
        assert_eq!(kinds(s.h), before, "{way}");
    }
}
