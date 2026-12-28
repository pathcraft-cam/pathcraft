//! M2c.12 through the headless harness: no selection filter outside the geometry mode (no
//! funnel button anywhere), and inside it one chip per kind the operation can use in the
//! mode's banner: a drill's circles and contours, all on at the start of each choosing; a chip
//! switched off leaves its kind out of the click and the hover. A profile or a pocket, which
//! use contours alone, get no chip.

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
use crate::view3d::filter::PickKind;
use crate::view3d::filter::PickKinds;
use crate::view3d::pick::Picked;
use egui::Key;
use egui::Modifiers;
use egui::accesskit::Role;
use egui::accesskit::Toggled;
use pathcraft_engine::preview::MoveClass;
use serde_json::json;

const CONTOUR: PickKind = PickKind::Contour;
const CIRCLE: PickKind = PickKind::Circle;

/// A corpus job open (its part file `part`), laid out tall.
fn open(job: &[u8], part: (&str, &[u8])) -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/job.json").into(), job.to_vec());
    host.files.insert(
        format!("{}/w/{}", crate::harness::DRIVE, part.0),
        part.1.to_vec(),
    );
    let mut h = harness_sized(shell_with(host), TALL);
    h.state_mut()
        .call("job.open", json!({ "path": crate::abs!("/w/job.json") }))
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

/// Corpus job 12 (a rectangle, contour 1, around a circle, contour 2) with a new drill whose
/// geometry is being chosen: both contours chosen at the start (All of the part).
fn drill_choosing() -> Harness<'static, Shell> {
    let mut h = open(
        include_bytes!("../../../corpus/12-nested-pockets/job.json"),
        (
            "part.dxf",
            include_bytes!("../../../corpus/12-nested-pockets/part.dxf"),
        ),
    );
    let mut s = Script::new(&mut h);
    s.click("Toolpaths");
    s.click("Add drill");
    s.click(SELECT_GEOMETRY);
    h
}

/// Whether the chip of `kind` is there, and toggled on.
fn chip(h: &Harness<'_, Shell>, kind: PickKind) -> Option<bool> {
    let n = h.query_by_label(kind.name())?;
    let node = n.accesskit_node();
    Some(node.toggled() == Some(Toggled::True))
}

fn chips_on(h: &Harness<'_, Shell>) -> PickKinds {
    h.state().geometry_mode().unwrap().kinds
}

fn chosen(h: &Harness<'_, Shell>) -> Vec<usize> {
    h.state().geometry_mode().unwrap().chosen.clone()
}

/// Hovers contour `curve` of `part` and clicks it; what the hover showed.
fn hover_and_click(s: &mut Script<'_, '_>, part: &str, curve: usize) -> Option<Picked> {
    let pos = crate::harness::contour_pos(s.shell(), part, curve).unwrap();
    s.hover_at("hover", pos);
    let hovered = s.shell().view().hovered().cloned();
    s.click_at("click a contour in the 3D view", pos, Modifiers::NONE);
    hovered
}

fn contour(curve: usize) -> Option<Picked> {
    Some(Picked::Contour {
        part: "plate".into(),
        curve,
    })
}

/// No funnel, no popover: outside the geometry mode nothing filters (a job with parts,
/// contours and a toolpath), and inside it neither.
#[test]
fn there_is_no_funnel_button_anywhere() {
    let gone = [
        "Selection filter",
        "Pick parts",
        "Pick toolpath segments",
        "Pick drawing contours",
    ];
    let mut h = pocket();
    h.get_by_label("Calculate all").click();
    h.run();
    for name in gone {
        assert!(h.query_by_label(name).is_none(), "{name}");
    }
    let mut s = Script::new(&mut h);
    s.click("Operation pocket");
    s.click(SELECT_GEOMETRY);
    for name in gone {
        assert!(s.h.query_by_label(name).is_none(), "{name} while choosing");
    }
    let h = drill_choosing();
    for name in gone {
        assert!(
            h.query_by_label(name).is_none(),
            "{name} while a drill chooses"
        );
    }
}

/// Outside the mode the pick rules of M2b.6 alone decide: a part, a contour and a toolpath
/// segment are all hovered and clicked.
#[test]
fn outside_the_mode_everything_is_picked() {
    let mut h = block();
    let mut s = Script::new(&mut h);
    let pos = s.shell().view().screen_pos([50.0, 30.0, 20.0]).unwrap();
    s.hover_at("hover", pos);
    assert_eq!(
        s.shell().view().hovered(),
        Some(&Picked::Part { id: "block".into() })
    );

    let mut h = pocket();
    let mut s = Script::new(&mut h);
    let pos = crate::harness::contour_pos(s.shell(), "plate", 0).unwrap();
    s.hover_at("hover", pos);
    assert_eq!(s.shell().view().hovered().cloned(), contour(0));
    s.click_at("3D view", pos, Modifiers::NONE);
    assert!(!s.shell().view().selection().is_empty());
    h.get_by_label("Calculate all").click();
    h.run();
    let (i, pos) = crate::harness::pickable_segment(&mut h, MoveClass::Cut).unwrap();
    let mut s = Script::new(&mut h);
    s.hover_at("hover", pos);
    assert!(matches!(s.shell().view().hovered(), Some(Picked::Segment(p)) if p.index == i));
}

/// A drill's banner shows two chips between its title and Done / Cancel, both on; they run no
/// command and are named for the accessibility tree.
#[test]
fn the_drill_banner_shows_a_chip_per_usable_kind() {
    let mut h = drill_choosing();
    let before = h.state().log().len();
    h.get_by_label("Choose the geometry of the new drill");
    assert_eq!(chip(&h, CIRCLE), Some(true));
    assert_eq!(chip(&h, CONTOUR), Some(true));
    assert_eq!(chip(&h, PickKind::Part), None);
    assert_eq!(chip(&h, PickKind::Segment), None);
    assert_eq!(chips_on(&h), PickKinds::of(&[CIRCLE, CONTOUR]));
    // Between the title and the buttons, circles first.
    let title = h
        .get_by_label("Choose the geometry of the new drill")
        .rect();
    let circles = h.get_by_label(CIRCLE.name()).rect();
    let contours = h.get_by_label(CONTOUR.name()).rect();
    let done = h.get_by_label(DONE).rect();
    assert!(title.bottom() <= circles.top() && circles.bottom() <= done.top());
    assert!(circles.right() <= contours.left());
    let banner = h.state().geometry_mode().unwrap().banner.unwrap();
    assert!(banner.contains_rect(circles) && banner.contains_rect(contours));
    // AccessKit: check boxes named "Pick circles" and "Pick contours" after "Pickable:", which
    // read as a filter (M2l.15), below what a click adds.
    h.get_by_label(crate::geometry_mode::FILTER);
    h.get_by_label("Click circles and contours to add or remove them");
    for kind in [CIRCLE, CONTOUR] {
        let n = h.get_by_role_and_label(Role::CheckBox, kind.name());
        assert_eq!(
            n.accesskit_node().toggled(),
            Some(Toggled::True),
            "{kind:?}"
        );
    }
    let mut s = Script::new(&mut h);
    s.click(CIRCLE.name());
    assert_eq!(chip(s.h, CIRCLE), Some(false));
    assert_eq!(
        s.h.get_by_role_and_label(Role::CheckBox, CIRCLE.name())
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );
    let ran: Vec<&str> = s.shell().log()[before..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| *id != crate::actions::CUT_REGION)
        .collect();
    assert!(ran.is_empty(), "the chips run no command: {ran:?}");
}

/// Circles off: the circle is greyed out of the hover and a click on it changes nothing; the
/// rectangle (a contour) is still added and removed. On again, the circle is picked.
#[test]
fn circles_off_leaves_the_circles_out() {
    let mut h = drill_choosing();
    let mut s = Script::new(&mut h);
    let start = chosen(s.h);
    assert_eq!(start, [0, 1]);
    s.click(CIRCLE.name());
    assert_eq!(chips_on(s.h), PickKinds::of(&[CONTOUR]));
    let c = s.shell().view().choosing().unwrap().clone();
    assert!(!c.allows(CIRCLE) && c.allows(CONTOUR));
    assert_eq!(hover_and_click(&mut s, "plate", 1), None);
    assert_eq!(chosen(s.h), start, "a click on the circle passes through");
    assert_eq!(hover_and_click(&mut s, "plate", 0), contour(0));
    assert_eq!(chosen(s.h), [1], "the rectangle is removed");
    s.click(CIRCLE.name());
    assert_eq!(hover_and_click(&mut s, "plate", 1), contour(1));
    assert!(chosen(s.h).is_empty());
}

/// Contours off: the rectangle is left out, the circle still picked.
#[test]
fn contours_off_leaves_the_contours_out() {
    let mut h = drill_choosing();
    let mut s = Script::new(&mut h);
    s.click(CONTOUR.name());
    assert_eq!(chips_on(s.h), PickKinds::of(&[CIRCLE]));
    assert_eq!(hover_and_click(&mut s, "plate", 0), None);
    assert_eq!(chosen(s.h), [0, 1]);
    assert_eq!(hover_and_click(&mut s, "plate", 1), contour(1));
    assert_eq!(chosen(s.h), [0]);
    // Both off: nothing is picked; Done still takes what is chosen.
    s.click(CIRCLE.name());
    assert!(chips_on(s.h).is_empty());
    assert_eq!(hover_and_click(&mut s, "plate", 1), None);
    assert_eq!(chosen(s.h), [0]);
}

/// The chips are not remembered: each choosing starts with all of them on.
#[test]
fn every_choosing_starts_with_every_chip_on() {
    let mut h = drill_choosing();
    let mut s = Script::new(&mut h);
    s.click(CIRCLE.name());
    s.click(CANCEL);
    assert!(s.shell().geometry_mode().is_none());
    assert!(s.shell().view().choosing().is_none());
    s.click(SELECT_GEOMETRY);
    assert_eq!(chip(s.h, CIRCLE), Some(true));
    assert_eq!(chips_on(s.h), PickKinds::of(&[CIRCLE, CONTOUR]));
    s.click(CONTOUR.name());
    s.click(DONE);
    s.click(SELECT_GEOMETRY);
    assert_eq!(chips_on(s.h), PickKinds::of(&[CIRCLE, CONTOUR]));
}

/// A profile and a pocket use contours alone: no chip; the banner says what a click adds, and
/// a circle of the drawing is a contour like any other.
#[test]
fn profile_and_pocket_have_no_chips() {
    let corpus: [(&[u8], &[u8], &str); 2] = [
        (
            include_bytes!("../../../corpus/06-profile-plate/job.json"),
            include_bytes!("../../../corpus/06-profile-plate/part.dxf"),
            "profile",
        ),
        (
            include_bytes!("../../../corpus/12-nested-pockets/job.json"),
            include_bytes!("../../../corpus/12-nested-pockets/part.dxf"),
            "inner",
        ),
    ];
    for (job, dxf, op) in corpus {
        let mut h = open(job, ("part.dxf", dxf));
        let mut s = Script::new(&mut h);
        s.click(&format!("Operation {op}"));
        s.click(SELECT_GEOMETRY);
        assert!(s.h.query_by_label(CIRCLE.name()).is_none(), "{op}");
        assert!(s.h.query_by_label(CONTOUR.name()).is_none(), "{op}");
        assert!(
            s.shell().geometry_mode().unwrap().chips().is_empty(),
            "{op}"
        );
        s.h.get_by_label("Click contours to add or remove them");
        // The last contour (corpus 12's circle) is picked as a contour.
        let n = s.shell().geometry_mode().unwrap().count;
        assert_eq!(
            hover_and_click(&mut s, "plate", n - 1),
            contour(n - 1),
            "{op}"
        );
    }
}

/// The keyboard skips greyed contours as the click does: Up and Down step over the contours
/// of a chip switched off, and Space leaves a current contour alone once its chip goes off.
#[test]
fn the_keyboard_skips_greyed_contours() {
    let mut h = drill_choosing();
    let mut s = Script::new(&mut h);
    let current = |s: &Script<'_, '_>| s.shell().geometry_mode().unwrap().current;
    s.click(CONTOUR.name());
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(1), "the rectangle is skipped");
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(1), "around the end, to the circle again");
    s.key("previous contour", Modifiers::NONE, Key::ArrowUp);
    assert_eq!(current(&s), Some(1));
    s.key("remove it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), [0]);
    // Circles off, contours on: the current circle is greyed, and Space leaves it alone.
    s.click(CONTOUR.name());
    s.click(CIRCLE.name());
    assert_eq!(chips_on(s.h), PickKinds::of(&[CONTOUR]));
    s.key("add it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), [0], "Space passes over a greyed contour");
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), Some(0));
    s.key("previous contour", Modifiers::NONE, Key::ArrowUp);
    assert_eq!(current(&s), Some(0), "the circle is skipped");
    // Both off: there is nothing to step to.
    s.click(CONTOUR.name());
    s.key("next contour", Modifiers::NONE, Key::ArrowDown);
    assert_eq!(current(&s), None);
    s.key("add it", Modifiers::NONE, Key::Space);
    assert_eq!(chosen(s.h), [0]);
}

/// Corpus job 9 (twelve circles of Ø 6.5 mm and the plate's outline) with its drill's geometry
/// being chosen: every contour chosen at the start (All of the part).
fn drill_grid_choosing() -> Harness<'static, Shell> {
    let mut h = open(
        include_bytes!("../../../corpus/09-drill-grid/job.json"),
        (
            "part.dxf",
            include_bytes!("../../../corpus/09-drill-grid/part.dxf"),
        ),
    );
    let mut s = Script::new(&mut h);
    s.click("Operation drill");
    s.click(SELECT_GEOMETRY);
    h
}

/// M2l.15: a click on a circle offers every circle of its diameter: the button adds the circles
/// of that diameter not chosen, as a click on each would, and removes none. A click on the
/// outline (no circle) takes the button away; with the circles' filter off it adds nothing.
#[test]
fn every_circle_of_the_clicked_ones_diameter_is_picked() {
    use crate::geometry_mode::SAME_DIAMETER;
    let mut h = drill_grid_choosing();
    let mut s = Script::new(&mut h);
    let d = s
        .shell()
        .view()
        .pick_scene()
        .unwrap()
        .drawing("plate")
        .unwrap()
        .clone();
    let all = chosen(s.h);
    assert_eq!(all.len(), 13);
    assert_eq!(d.circles.len(), 12);
    let outline = (0..13).find(|c| !d.is_circle(*c)).unwrap();
    assert!(
        d.diameters.iter().all(|&x| (x - 6.5).abs() < 1e-9),
        "{:?}",
        d.diameters
    );
    // No circle clicked yet: no button.
    assert!(s.h.query_by_label(SAME_DIAMETER).is_none());
    let picked: Vec<usize> = d.circles[..3].to_vec();
    for &c in &picked {
        hover_and_click(&mut s, "plate", c);
    }
    let left: Vec<usize> = all
        .iter()
        .copied()
        .filter(|c| !picked.contains(c))
        .collect();
    assert_eq!(chosen(s.h), left);
    let before = s.shell().log().len();
    s.click(SAME_DIAMETER);
    assert_eq!(
        chosen(s.h),
        all,
        "the three circles are back, nothing removed"
    );
    let ran: Vec<&str> = s.shell().log()[before..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| *id != crate::actions::CUT_REGION)
        .collect();
    assert!(ran.is_empty(), "it runs no command: {ran:?}");
    // Clicked again, it changes nothing.
    s.click(SAME_DIAMETER);
    assert_eq!(chosen(s.h), all);
    // The outline is no circle: no button.
    hover_and_click(&mut s, "plate", outline);
    assert!(s.h.query_by_label(SAME_DIAMETER).is_none());
    // With the circles left out of the click, the button adds none of them.
    hover_and_click(&mut s, "plate", picked[0]);
    let without = chosen(s.h);
    assert!(!without.contains(&picked[0]));
    s.click(CIRCLE.name());
    s.click(SAME_DIAMETER);
    assert_eq!(chosen(s.h), without);
}
